//! The numeric plane — `| … |`.
//!
//! The other pole of the emblem. Inside the boundary the values are quantities,
//! and every operator means what its abstract sense becomes when applied to
//! one: `$` assembles, and the free monoid on one generator is the naturals, so
//! it adds; `[M]` converges many into one, so it folds; `^` is an involution,
//! so it negates; `/` interprets under a regime, so it is the modulus.
//!
//! And because `^` is an involution it is a half turn, so the plane has the
//! thing whose square is that: `i`, the quarter turn. It needs no operator of
//! its own — `($ 2 ([product] 3 i))` is `2+3i` out of glyphs that were already
//! here — only the readings a turn has that a fold cannot give: `[flat]`,
//! `[turned]`, `[conjugate]`, `[norm]`. What a turn does not extend to says so
//! rather than guessing: `[less]`, `[more]`, `[max]`, `[min]` and `/` all want a
//! line to work on, and a turned quantity is off to one side of it.
//!
//! And because a value here may be **many** quantities rather than one, the
//! same reinterpretation reaches linear algebra. A quoted list is an
//! [`Extent`]: `'(1 2 3)` is a vector, `'('(1 2) '(3 4))` is a matrix, and the
//! quote is what tells either from `(1 2 3)`, which is a sequence answering its
//! last — the distinction the syntax plane already draws between a list and a
//! group. Nothing was added to say so. `$` adds side by side, `^` negates
//! entrywise, `[product]` contracts, and `[reciprocal]` — still the inverse
//! under this plane's multiplication — inverts a matrix, because that is what
//! this plane's multiplication now is. Only the readings arrangement has that
//! arithmetic cannot give are named: `[transpose]`, `[determinant]`, `[rank]`,
//! `[solve]`, `[identity]`.
//!
//! **Nothing here fires.** That is what keeps cost readable off the page: you
//! can see the boundary, and you know what is inside it spends nothing. It is
//! also why this is a separate file — the rule that the plane is free is a
//! property of everything in it, and a reader checking that claim should be
//! able to read one thing.
//!
//! A child module rather than a sibling, because it works on [`Engine`]'s own
//! state — the ports a name is bound in, the record a crossing reads, the oracle-start events
//! `[calls]` counts — and a child can see what its parent keeps private.

use std::cmp::Ordering;

use super::{gematria, symbol_text, Engine, ExecutionEvent, Functions};
use crate::extent::Extent;
use crate::number::{Number, NumberError};
use crate::syntax::Expr;
use crate::value::Value;

impl Engine<'_> {
    /// Evaluate one form in the numeric plane — one quantity, or many.
    ///
    /// Each operator keeps its abstract meaning and finds what that becomes
    /// when the values are numbers: `$` assembles, so it adds; `[M]` converges
    /// many into one, so it folds; `^` is an involution, so it negates; `/`
    /// interprets under a regime, so it is the modulus. Nothing here fires a
    /// model, which is what makes the plane free.
    pub(super) fn quantity(
        &mut self,
        expr: &Expr,
        functions: &Functions,
    ) -> Result<Extent, NumberError> {
        // The numeric plane has no trampoline: every nested form is a Rust
        // frame, and a recursive macro here descends one level per call. It is
        // the tightest of the three recursive paths and the one that sets the
        // ceiling.
        if !self.enter() {
            return Err("nested deeper than the runtime can follow".to_string());
        }
        let answer = self.quantity_inner(expr, functions);
        self.leave();
        answer
    }

    /// The same, where only one quantity has a reading.
    ///
    /// A gate reads one decision, a regime is one modulus, a framing shifts by
    /// one amount, an order relates two points on a line. None of them has a
    /// meaning over many, and taking the first entry would be a wrong answer in
    /// the shape of a right one — so each of them comes through here and says
    /// what it wanted.
    fn scalar(
        &mut self,
        expr: &Expr,
        functions: &Functions,
        what: &str,
    ) -> Result<Number, NumberError> {
        self.quantity(expr, functions)?.number(what)
    }

    // One exhaustive match over the AST, like `substitute` and `freshen`: the
    // length tracks the language rather than any complexity worth extracting.
    #[allow(clippy::too_many_lines)]
    fn quantity_inner(
        &mut self,
        expr: &Expr,
        functions: &Functions,
    ) -> Result<Extent, NumberError> {
        match expr {
            // A numeral is itself; any other word is a name to look up. That is
            // the rule that lets a value bound in the text plane be used here —
            // and a name bound to a LIST reads as the extent that list is,
            // which is how a vector computed in one form reaches the next.
            Expr::Symbol(name) => match self.ports.get(name).cloned() {
                Some(Value::Text(text)) => Number::parse(&text).map(Extent::One),
                Some(Value::Syntax(program)) => self.extent_of(&program, functions),
                Some(Value::Context(_)) => Err("a context tree is not a numeric quantity".into()),
                None => self
                    .shifted(Number::parse(name).map_err(|_| {
                        format!("`{name}` is neither a quantity nor a name bound to one")
                    })?)
                    .map(Extent::One),
            },
            // A prompt cannot be asked here, so it must already read as one.
            // Text becomes quantity through a crossing — `([gematria] "…")` —
            // rather than by a default reading nobody chose.
            Expr::Prompt(text) => self
                .shifted(Number::parse(text).map_err(|_| {
                    format!(
                        "{text:?} is text, not a quantity — read it with a crossing \
                         like `([gematria] …)` or `([length] …)`"
                    )
                })?)
                .map(Extent::One),
            // `$` assembles. The free monoid on one generator is the natural
            // numbers under addition, so assembling quantity IS adding it — and
            // the empty assembly is the identity, which is zero. Over many it
            // adds side by side, which is the same monoid with a shape on it:
            // the shapes must agree, because there is no sum of a vector of
            // three and a vector of four that anyone chose.
            Expr::Concat(items) => {
                let mut total: Option<Extent> = None;
                for item in items {
                    let value = self.quantity(item, functions)?;
                    total = Some(match total {
                        None => value,
                        Some(sofar) => sofar.add(&value)?,
                    });
                }
                Ok(total.unwrap_or(Extent::One(Number::ZERO)))
            }
            // `^` is an involution in both planes: orientation there, sign here.
            // Entrywise over many — the additive inverse of an extent is the
            // extent of additive inverses, and it is still its own undoing.
            Expr::Invert(inner) => Ok(self.quantity(inner, functions)?.negated()),
            // `/` interprets its body under a regime. A model there, a modulus
            // here — clock arithmetic, and the digital roots numerology needs.
            Expr::Model { selector, body } => {
                let regime = Number::parse(selector.as_str())
                    .map_err(|_| format!("`{selector}` is not a regime"))?;
                self.quantity(body, functions)?
                    .map(&|value| value.modulo(regime))
            }
            // A lambda applied inside the numeric plane, same rule as outside.
            Expr::Compose(items) if matches!(items.first(), Some(Expr::Function { name, .. }) if name.is_empty()) =>
            {
                let Some(Expr::Function { params, body, .. }) = items.first() else {
                    unreachable!("guarded above")
                };
                let (params, body) = (params.clone(), body.as_ref().clone());
                let args = items[1..].to_vec();
                match self.apply("", params, &body, &args) {
                    Some(expanded) => self.quantity(&expanded, functions),
                    None => Err("a lambda did not apply".to_string()),
                }
            }
            // A sequence answers with its last, exactly as a group does.
            Expr::Program(items) | Expr::Compose(items) | Expr::Numeric(items) => {
                let mut last = Extent::One(Number::ZERO);
                for item in items {
                    last = self.quantity(item, functions)?;
                }
                Ok(last)
            }
            // `[M]` converges many into one — a fold, with `M` naming the
            // operation, and the crossings from the other plane living in the
            // same slot because a crossing IS a mediation.
            Expr::Square { mediator, branches } => {
                self.mediate_quantity(&symbol_text(mediator), branches, functions)
            }
            // The gate is unchanged, and is the joint between the planes: a
            // comparison here answers 0 or 1, which is what `%` already reads.
            Expr::Conditional {
                condition,
                when_yes,
                when_no,
            } => {
                let decision = self.scalar(condition, functions, "a gate")?;
                let taken = if decision == Number::ZERO {
                    when_no
                } else {
                    when_yes
                };
                self.quantity(taken, functions)
            }
            // Naming one quantity, and the same invariant as in the text plane:
            // the value is computed once, however often the name appears. Many
            // is bound as the list it is, so it spreads, destructures, and is
            // counted exactly as a written list would be.
            Expr::Bind { name, value, body } => {
                let bound = self.quantity(value, functions)?;
                let previous = self.ports.insert(name.clone(), carried(&bound));
                let result = self.quantity(body, functions);
                match previous {
                    Some(prior) => self.ports.insert(name.clone(), prior),
                    None => self.ports.remove(name),
                };
                result
            }
            // Recursion lives here, exactly as it does in the text plane: a
            // macro calling itself through a gate, bounded by the same budget.
            Expr::Call { name, args } => {
                let expanded = self
                    .expand_call(name, args, functions)
                    .ok_or_else(|| format!("`{name}` did not expand"))?;
                self.quantity(&expanded, functions)
            }
            // A quoted group is a LIST, here as everywhere else — so this is
            // where an extent is written. Its elements are quantity forms
            // rather than inert syntax, because nothing in this plane costs
            // anything to evaluate: `'(x y ([sum] a b))` is how a vector is
            // built out of what a run worked out.
            Expr::Quote(inner) => match inner.as_ref() {
                Expr::Compose(items) => self.extent_of(&Expr::Compose(items.clone()), functions),
                other => self.quantity(other, functions),
            },
            // Transparent wrappers, as in the deterministic calculus.
            Expr::Unquote(inner) | Expr::Dream(inner) => self.quantity(inner, functions),
            // `->` is composition: each stage receives the last as `it`.
            Expr::Forward(from, to) | Expr::Backflow(to, from) => {
                let input = self.quantity(from, functions)?;
                let previous = self.ports.insert("it".to_string(), carried(&input));
                let result = self.quantity(to, functions);
                match previous {
                    Some(prior) => self.ports.insert("it".to_string(), prior),
                    None => self.ports.remove("it"),
                };
                result
            }
            // `(.)`: the free identity — reads back whatever `it` already
            // is, same as writing `it` itself.
            Expr::Identity => self.quantity(&Expr::Symbol("it".to_string()), functions),
            // `+` frames. In the text plane a framing reaches every prompt in
            // its scope; here it reaches every quantity written in its scope,
            // which is the same statement with the plane's own values in it.
            //
            // So this is map: `|(+ 10 ([sum] 1 2 3))|` is 36, not 16. Framing
            // has never been an operation applied to a RESULT — it is applied
            // to each thing inside, and the result is whatever that then makes.
            // The alternative reading, shifting the answer once, is `$`, which
            // already exists and needs no second glyph.
            //
            // It is also the uniform shift over an extent, and the reason `$`
            // can insist on agreeing shapes: `(+ 10 '(1 2))` is `'(11 12)`
            // because a framing reaches the leaves, and the leaves of a list
            // are its elements.
            //
            // A name is not a literal, so it is not shifted: it stands for a
            // quantity settled elsewhere, exactly as a port's value in the text
            // plane arrives already worded and is not re-framed. That is what
            // keeps `(+ 10 (= x 5 ($ x x)))` at 30 rather than 50 — the 5 is
            // written here and takes the shift once, and both uses of `x` read
            // what it settled to.
            Expr::Context { context, body } => {
                // The framing is read OUTSIDE the framings already in scope, so
                // an enclosing `+` does not shift it. The text plane says the
                // same: a framing is interpolated rather than fired, and only a
                // firing consults `self.context` — so an inner framing's words
                // arrive as written, not wrapped in the outer one's.
                //
                // Without this, nesting would compound: `(+ 2 (+ 3 …))` would
                // shift each leaf by seven rather than five, because the inner
                // three would have taken the outer two on its way past.
                let held = std::mem::take(&mut self.shifts);
                let shift = self.scalar(context, functions, "a framing");
                self.shifts = held;
                self.shifts.push(shift?);
                let result = self.quantity(body, functions);
                self.shifts.pop();
                result
            }
            other => Err(format!(
                "{} has no reading as a quantity",
                crate::syntax::format(other)
            )),
        }
    }

    /// A list read as an extent: each element in its own right, in order.
    ///
    /// The one place many is made. A group that is not a list stays a sequence,
    /// which is why this is reached from a quote and from a bound syntax value
    /// and from nowhere else.
    fn extent_of(&mut self, expr: &Expr, functions: &Functions) -> Result<Extent, NumberError> {
        match expr {
            Expr::Compose(items) => {
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    out.push(self.quantity(item, functions)?);
                }
                Ok(Extent::Many(out))
            }
            other => self.quantity(other, functions),
        }
    }

    /// A written quantity, plus every framing in scope.
    ///
    /// Nested framings accumulate rather than shadow, which is the text plane's
    /// rule too: an inner `+` adds to the outer one instead of replacing it, so
    /// what a leaf sees is everything written around it.
    fn shifted(&self, value: Number) -> Result<Number, NumberError> {
        self.shifts
            .iter()
            .try_fold(value, |total, shift| total.add(*shift))
    }

    // Read a tree without invoking the general evaluator: even a malformed
    // observer operand must not acquire inputs, run a prompt, or mutate evidence.
    fn context_quantity_operand(
        &mut self,
        expr: &Expr,
        functions: &Functions,
        budget: &mut crate::ContextBudget,
    ) -> Result<crate::ContextSelection, NumberError> {
        if !self.enter() {
            return Err("context observation nesting limit exceeded".into());
        }
        let result = (|| {
            budget.claim(1)?;
            match expr {
                Expr::Symbol(name) => self
                    .ports
                    .get(name)
                    .and_then(Value::as_context)
                    .cloned()
                    .ok_or_else(|| format!("`{name}` is not bound to a context tree")),
                Expr::Identity => self
                    .flow_value
                    .as_ref()
                    .and_then(Value::as_context)
                    .cloned()
                    .ok_or_else(|| "no context tree is flowing into this observation".into()),
                Expr::ContextSelect(items) => {
                    self.select_context_budgeted(items, functions, budget)
                }
                Expr::Call { name, args } => {
                    let expanded = self
                        .expand_call(name, args, functions)
                        .ok_or("context observation operand did not expand")?;
                    self.context_quantity_operand(&expanded, functions, budget)
                }
                _ => Err(
                    "context observations require a bound tree, selection, or pure selection macro"
                        .into(),
                ),
            }
        })();
        self.leave();
        result
    }

    /// Every branch, evaluated, then joined into one.
    ///
    /// The fold, and the one rule that makes a fold read the same whether the
    /// many is written as branches or held in a list: **one extent is itself a
    /// many**, so `([sum] '(2 4 9))` converges its elements and answers fifteen
    /// while `([sum] u v)` converges two vectors and answers a vector. Both are
    /// "converge what you were given"; they differ in what they were given.
    ///
    /// `None` where there was nothing at all, which only an empty list can be —
    /// the parser refuses a mediator with no branches. The caller says what
    /// nothing folds to, because that is the operation's identity and not the
    /// fold's.
    fn converge(
        &mut self,
        branches: &[Expr],
        functions: &Functions,
        join: &dyn Fn(&Extent, &Extent) -> Result<Extent, NumberError>,
    ) -> Result<Option<Extent>, NumberError> {
        let mut values = Vec::with_capacity(branches.len());
        for branch in branches {
            values.push(self.quantity(branch, functions)?);
        }
        if values.len() == 1 {
            if let Extent::Many(items) = &values[0] {
                let items = items.clone();
                values = items;
            }
        }
        // A vector of one entry is its entry: a degenerate extent folds with a
        // lone quantity rather than refusing the shape. This is what lets a
        // cipher shift a single codepoint — `([sum] 3 ([ords] "A"))` is 68 —
        // without the caller flattening by hand.
        let values = values
            .into_iter()
            .map(|value| match value {
                // Only a lone scalar unwraps; a one-row matrix stays a matrix,
                // because `std-as-row` is `Many([Many([...])])` and flattening
                // it would turn a 1 by n into a vector of n.
                Extent::Many(items) if items.len() == 1 => {
                    match items.into_iter().next().unwrap() {
                        Extent::One(one) => Extent::One(one),
                        kept @ Extent::Many(_) => Extent::Many(std::iter::once(kept).collect()),
                    }
                }
                other => other,
            })
            .collect::<Vec<_>>();
        let mut total: Option<Extent> = None;
        for value in values {
            total = Some(match total {
                None => value,
                Some(sofar) => join(&sofar, &value)?,
            });
        }
        Ok(total)
    }

    /// A mediator in the numeric plane: a fold, a comparison, or a crossing.
    ///
    /// Crossings are mediations rather than separate forms: turning text into
    /// quantity converges one plane's value into the other's.
    // Exhaustive over the crossings, for the same reason as the evaluator: a
    // wildcard would silently swallow a mediation added later.
    #[allow(clippy::too_many_lines)]
    fn mediate_quantity(
        &mut self,
        operation: &str,
        branches: &[Expr],
        functions: &Functions,
    ) -> Result<Extent, NumberError> {
        // A written `,` spreads a list into branches, here as at every other
        // call site. What it no longer does is happen without being written:
        // a list operand IS a value in this plane now, and `([product] 3 v)`
        // has to be able to scale one rather than flatten it.
        let spread = self.spread(branches);
        let branches: &[Expr] = &spread;
        let text_of = |engine: &mut Self, expr: &Expr| -> String {
            match expr {
                Expr::Source => crate::syntax::format(engine.root),
                other => engine.interpolate(other, functions),
            }
        };
        let first = || branches.first().unwrap_or(&Expr::Ask).clone();
        match operation {
            // ── crossings: the other plane read as quantity ──
            "gematria" => {
                let text = text_of(self, &first());
                Ok(Extent::integer(gematria(&text)))
            }
            "length" => {
                let text = text_of(self, &first());
                Ok(Extent::integer(text.chars().count() as i128))
            }
            // ── crossings with a shape: text as its codepoints ──
            //
            // `[gematria]` sums a whole text, which is a hash of it, and a
            // hash cannot be undone. The two crossings here carry the SAME
            // information both ways — every character in, every character
            // back — which is what makes a cipher expressible in the language
            // at all: shift, wrap, and re-read, without a model ever seeing
            // the plaintext.
            "ords" => {
                let text = text_of(self, &first());
                Ok(Extent::Many(
                    text.chars()
                        .map(|c| Extent::integer(i128::from(c as u32)))
                        .collect(),
                ))
            }
            // ── the Caesar step ──────────────────────────────────────────
            //
            // `([shift] n xs)` moves every quantity in `xs` forward by `n`,
            // wrapping at the Unicode range. It is the one arithmetic step a
            // cipher needs that the plane's folds cannot give: `[sum]` folds a
            // list to ONE number, and a cipher must keep one number per
            // letter. Written beside `[ords]`/`[text]`, it completes the
            // round trip — ords, shift, text — with nothing above it needing
            // to know the runtime exists at all. A negative `n` shifts back,
            // so the same crossing deciphers.
            "shift" => {
                const SPAN: i128 = 0x11_0000;
                let [move_by, values] = branches else {
                    return Err("`shift` takes a step and the codepoints to move".to_string());
                };
                let step = self
                    .quantity(move_by, functions)?
                    .number("a `shift` step")?
                    .truncated();
                let items: Vec<i128> = match self.quantity(values, functions)? {
                    Extent::One(number) => vec![number.truncated()],
                    Extent::Many(items) => items
                        .into_iter()
                        .map(|item| {
                            item.number("a `shift` codepoint")
                                .map(|number| number.truncated())
                        })
                        .collect::<Result<Vec<_>, _>>()?,
                };
                Ok(Extent::Many(
                    items
                        .into_iter()
                        .map(|code| {
                            let moved = (code + step).rem_euclid(SPAN);
                            Extent::integer(moved)
                        })
                        .collect(),
                ))
            }
            // ── the keyed veil ───────────────────────────────────────────
            //
            // `([veil] key text-or-codes)` moves every codepoint by the
            // codepoint of the key character at its position, wrapping — a
            // Vigenère over the whole Unicode range. The key is read as text
            // and repeats as long as the message; an empty key is refused,
            // because a veil with no key is no veil. `([unveil] key codes)`
            // is the same crossing with the step negated, so the pair is one
            // operation read two ways and nobody can veil with one and
            // forget how to unveil. Given a text instead of codepoints, the
            // veil crosses it itself, so `([veil] "k" "hi")` answers the
            // veiled text directly.
            "veil" | "unveil" => {
                let [key, values] = branches else {
                    return Err("`veil` takes a key and the text or codepoints to veil".to_string());
                };
                let key_text = text_of(self, key);
                let steps: Vec<i128> = key_text.chars().map(|c| i128::from(c as u32)).collect();
                if steps.is_empty() {
                    return Err("`veil` needs a key with at least one character".to_string());
                }
                let turning = if operation == "veil" { 1 } else { -1 };
                let veiled = |code: i128, step: i128| -> Extent {
                    const SPAN: i128 = 0x11_0000;
                    Extent::integer((code + turning * step).rem_euclid(SPAN))
                };
                // A text in the second place is crossed first: the veil is
                // one step, not two spellings of a pipeline.
                match self.quantity(values, functions)? {
                    Extent::One(number) => Ok(veiled(number.truncated(), steps[0])),
                    Extent::Many(items) => {
                        let mut moved = Vec::with_capacity(items.len());
                        for (index, item) in items.into_iter().enumerate() {
                            let code = item.number("a `veil` codepoint")?.truncated();
                            moved.push(veiled(code, steps[index % steps.len()]));
                        }
                        Ok(Extent::Many(moved))
                    }
                }
            }
            "lines" => {
                let topic = text_of(self, &first());
                let found = self.record.recall(
                    &topic,
                    crate::eval::FLASHBACK_LINES,
                    crate::eval::FLASHBACK_CHARS,
                );
                Ok(Extent::integer(found.lines.len() as i128))
            }
            // ── measures of the run itself: the meta pole ──
            "calls" => Ok(Extent::integer(
                self.events
                    .iter()
                    .filter(|event| matches!(event, ExecutionEvent::PromptStarted { .. }))
                    .count() as i128,
            )),
            "context-count" | "context-tokens" | "context-charge" | "context-charges"
            | "context-spans" => {
                if branches.len() != 1 {
                    return Err(format!("`{operation}` requires exactly one context value"));
                }
                let mut budget = crate::ContextBudget::new(self.context_visits);
                let selection =
                    self.context_quantity_operand(&branches[0], functions, &mut budget)?;
                budget.claim(selection.nodes().len())?;
                match operation {
                    "context-count" => Ok(Extent::integer(selection.nodes().len() as i128)),
                    "context-tokens" => Ok(Extent::integer(
                        selection
                            .nodes()
                            .iter()
                            .map(|node| node.len() as i128)
                            .sum(),
                    )),
                    "context-charge" => Ok(Extent::integer(
                        selection
                            .nodes()
                            .iter()
                            .map(|node| i128::from(node.charge()))
                            .sum(),
                    )),
                    "context-charges" => Ok(Extent::Many(
                        selection
                            .nodes()
                            .iter()
                            .map(|node| Extent::integer(i128::from(node.charge())))
                            .collect(),
                    )),
                    _ => Ok(Extent::Many(
                        selection
                            .nodes()
                            .iter()
                            .map(|node| Extent::integer(node.len() as i128))
                            .collect(),
                    )),
                }
            }
            "record" => Ok(Extent::integer(self.record.len() as i128)),
            "atoms" => Ok(Extent::integer(
                crate::syntax::format(self.root).chars().count() as i128,
            )),
            // ── folds ──
            "sum" | "add" => Ok(self
                .converge(branches, functions, &|left, right| left.add(right))?
                .unwrap_or(Extent::One(Number::ZERO))),
            // The product, and the whole of linear algebra's multiplication
            // with it: a lone quantity scales, two vectors contract to their
            // inner product, a matrix and a vector give an image, two matrices
            // compose. One operation, of which the plane previously knew only
            // the one-by-one case.
            "product" | "times" => Ok(self
                .converge(branches, functions, &|left, right| left.product(right))?
                .unwrap_or(Extent::One(Number::ONE))),
            "max" | "min" => {
                let greater = operation == "max";
                let picked = self.converge(branches, functions, &|left, right| {
                    left.zip(right, "a comparison", &|left, right| {
                        let take = if greater {
                            right.compare(left)? == Ordering::Greater
                        } else {
                            right.compare(left)? == Ordering::Less
                        };
                        Ok(if take { right } else { left })
                    })
                })?;
                picked.ok_or_else(|| format!("`{operation}` needs something to compare"))
            }
            // ── comparisons: answer 0 or 1, so `%` reads them unchanged ──
            "less" | "same" | "more" => {
                let [left, right] = branches else {
                    return Err(format!("`{operation}` compares exactly two quantities"));
                };
                // `same` over two texts that are not quantities compares them
                // exactly, character for character: what a host policy needs to
                // ask "is this reply `nothing`?" without a model or a hash.
                // Quantities still compare as quantities, so `([same] 1 2/2)`
                // is 1 as before.
                let quantities = (
                    self.quantity(left, functions),
                    self.quantity(right, functions),
                );
                let (left, right) = match quantities {
                    (Ok(left), Ok(right)) => (left, right),
                    _ if operation == "same" => {
                        let (left, right) = (text_of(self, left), text_of(self, right));
                        return Ok(Extent::One(if left == right {
                            Number::ONE
                        } else {
                            Number::ZERO
                        }));
                    }
                    (left, right) => (left?, right?),
                };
                // `same` is structural and needs no line to sit on, so it reads
                // a turned quantity — and a whole extent — as readily as a flat
                // number. `less` and `more` do need a line, and refuse when
                // there is none, whether because the quantity is turned or
                // because there are many of them.
                let holds = match operation {
                    "less" | "more" => {
                        let (left, right) = (
                            left.number(&format!("`{operation}`"))?,
                            right.number(&format!("`{operation}`"))?,
                        );
                        let wanted = if operation == "less" {
                            Ordering::Less
                        } else {
                            Ordering::Greater
                        };
                        left.compare(right)? == wanted
                    }
                    _ => left == right,
                };
                Ok(if holds {
                    Extent::One(Number::ONE)
                } else {
                    Extent::One(Number::ZERO)
                })
            }
            // ── the one constructor: a list with something on the front ──
            //
            // `map` and `filter` were the last things missing from the Lisp,
            // and the obstacle was never `$`'s evaluation strategy (see
            // `docs/PLAN_LISP.md` §0c). It was that building a list of unknown
            // length needs a cons, and every way of writing one goes through a
            // quote — `'(,head ,tail)` — where the quote makes everything
            // inside it data, so neither the head nor the tail substitutes.
            //
            // A mediator has no such problem: it RUNS its operands, which is
            // exactly what `$` declines to do. So the constructor is a name
            // rather than a glyph, it adds no token, and the decision to leave
            // `$` alone stands untouched.
            //
            // Exactly two operands, and the second must be a list. A variadic
            // `[list]` would be the same conjuring `[identity]` is bounded for,
            // and an append that lifted a lone scalar is the reading that was
            // tried and reverted for `$` — it makes `(cons '(1 2) '(3))`
            // ambiguous between one list on the front and two elements.
            "cons" if branches.len() == 2 => {
                let head = self.quantity(&branches[0], functions)?;
                let tail = self.quantity(&branches[1], functions)?;
                let Extent::Many(mut items) = tail else {
                    return Err("`cons` needs a list to put something on the front of".to_string());
                };
                items.insert(0, head);
                Ok(Extent::Many(items))
            }
            "cons" => Err(
                "`cons` takes exactly two: a value and the list it goes on the front of"
                    .to_string(),
            ),
            // `[count]` and `[empty]` read a LIST as readily as they count
            // branches — one name, one meaning, the plane deciding which. A
            // list arrives as a single branch holding a sequence; branches
            // arrive as themselves.
            // Everything spread away: an empty list folded.
            "count" if branches.is_empty() => Ok(Extent::One(Number::ZERO)),
            "empty" if branches.is_empty() => Ok(Extent::One(Number::ONE)),
            "count" | "empty" if branches.len() == 1 => {
                // Written as a list, or a name standing for one, without
                // evaluating anything — then, failing that, whatever the branch
                // works out to, so a computed extent is counted too. Anything
                // that is not many is one thing, which is what it always was.
                let size = match self.list_operand(&branches[0]) {
                    Some(items) => items.len(),
                    None => self
                        .quantity(&branches[0], functions)
                        .map_or(1, |value| value.width()),
                };
                Ok(if operation == "count" {
                    Extent::integer(size as i128)
                } else if size == 0 {
                    Extent::One(Number::ONE)
                } else {
                    Extent::One(Number::ZERO)
                })
            }
            // Emptiness over branches: a fold always has some, so this is `0`
            // — the answer that makes `%` read it without a special case.
            "empty" => Ok(Extent::One(Number::ZERO)),
            // How many branches there are, without reading any of them. The
            // one measure a fold cannot give you: `[sum]` over a sample tells
            // you the total, and a mean needs the count as well — with no
            // variadic macros, a caller could otherwise only write the count
            // in by hand and be wrong when the sample changed.
            "count" => Ok(Extent::integer(branches.len() as i128)),
            // Magnitude. Expressible as a macro through the trichotomy gate,
            // and here anyway because every deviation-from-the-mean wants it
            // and the macro spelling costs three nested forms per use.
            //
            // Turned, it is the square root of the norm, which is usually
            // irrational — `[abs]` gives it when it is exact and names `[norm]`
            // when it is not, rather than rounding at a precision nobody chose.
            // Over many it is the size of the whole, by the same rule: the root
            // of the norm, exactly or not at all.
            "abs" => self.quantity(&first(), functions)?.magnitude(),
            // ── the quarter turn: the parts of a quantity, and its two sizes ──
            //
            // `^` is an involution, so it is a half turn; `i` is the thing whose
            // square is that. A quantity is written `($ 2 ([product] 3 i))` —
            // there is no second glyph, because `$` already assembles and
            // `[product]` already multiplies, and a turn is not a new operation.
            //
            // These four are the readings a turn needs that no fold gives: the
            // parts on their own, the reflection, and the size that is always
            // exact. Each says something about a quantity and nothing about
            // arrangement, so each reaches the leaves of an extent and leaves
            // its shape alone.
            "flat" => self
                .quantity(&first(), functions)?
                .map(&|value| Ok(value.flat_part())),
            "turned" => self
                .quantity(&first(), functions)?
                .map(&|value| Ok(value.turn_part())),
            "conjugate" => self
                .quantity(&first(), functions)?
                .map(&|value| Ok(value.conjugate())),
            // `a² + b²` — a quantity times its own conjugate, summed over
            // however many there are. The one measure of size that is always
            // exact, which is why `[abs]` points here when its own root is not.
            "norm" => Ok(Extent::One(self.quantity(&first(), functions)?.norm()?)),
            // The exact square root, where the plane has one — and a negative
            // quantity does, since the turn is exactly the thing whose square
            // is `^1`. Irrational, it refuses, on the same rule as everything
            // else here.
            "root" => self
                .quantity(&first(), functions)?
                .map(&crate::number::Number::root),
            // The nearest quantity on a coarser grid: `([round] value limit)`
            // where `limit` bounds the denominator.
            //
            // The plane is exact, and exactness compounds under iteration —
            // Newton's method on nine converges to a value that is three to
            // eleven figures and prints as a ratio of eleven-digit integers.
            // Without this, every iterative method here eventually produces an
            // answer no one can read, which is the complaint about floats
            // arriving from the other direction. Rounding is a thing a program
            // ASKS for, at a grid it names, rather than something the plane
            // does silently at a precision nobody chose.
            "round" | "nearest" => {
                let [value, limit] = branches else {
                    return Err(
                        "`round` takes a quantity and a bound on its denominator".to_string()
                    );
                };
                let value = self.quantity(value, functions)?;
                let limit = self.scalar(limit, functions, "a rounding grid")?;
                value.map(&|value| value.nearest(limit))
            }
            // The inverse under this plane's multiplication — `1/a` for one
            // quantity, and the matrix inverse for many, because the inverse
            // follows whatever the multiplication is. `(^ …)` and this are the
            // plane's two inverses, one for each of its operations.
            "reciprocal" => self.quantity(&first(), functions)?.reciprocal(),
            // ── arrangement: what many has that one does not ──
            //
            // Everything above says something about quantities. These say
            // something about how they are laid out, which is the part
            // arithmetic has no word for — so each of them is named, and there
            // are exactly as many as the subject needs.
            "transpose" => self.quantity(&first(), functions)?.transposed(),
            "determinant" => Ok(Extent::One(
                self.quantity(&first(), functions)?.determinant()?,
            )),
            "rank" => Ok(Extent::integer(
                self.quantity(&first(), functions)?.rank()? as i128
            )),
            // `([solve] a b)` — the x with a·x = b, exactly. The reason this
            // plane refused floats, arriving at its use.
            "solve" => {
                let [matrix, target] = branches else {
                    return Err("`solve` takes a matrix and what it should equal".to_string());
                };
                let matrix = self.quantity(matrix, functions)?;
                let target = self.quantity(target, functions)?;
                matrix.solve(&target)
            }
            // The unit of `[product]`, which a program cannot write out at a
            // size it worked out for itself.
            "identity" => {
                let size = self.scalar(&first(), functions, "an identity")?;
                if !size.is_integer() || size.truncated() < 0 {
                    return Err(format!(
                        "an identity has a whole number of rows, not {size}"
                    ));
                }
                Extent::identity(size.truncated().unsigned_abs() as usize)
            }
            other => Err(format!("`{other}` is not a numeric mediation")),
        }
    }
}

/// What a name binds to, when this plane settles one.
///
/// One quantity crosses out as its figures, which is SPEC property 3 and the
/// reason `|($ n 1)|` composes with a `(= n …)` written in the text plane. Many
/// crosses out as the list it is — a value the rest of the language already
/// carries, so `,` spreads it, a parameter list destructures it, `[count]`
/// counts it, and reading the name back here gives the same extent.
fn carried(value: &Extent) -> Value {
    match value {
        Extent::One(number) => Value::text(number.to_string()),
        many @ Extent::Many(_) => Value::syntax(many.to_expr()),
    }
}
