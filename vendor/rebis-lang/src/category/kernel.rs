//! A pure, explicitly typed bicartesian closed calculus inside `(__ T t)`.
//!
//! Types and terms are checked before reduction. Model prompts, host calls,
//! recursion and unresolved symbols cannot enter this calculus. Equality
//! certificates implement reflexivity, symmetry, transitivity, congruence,
//! and the beta/eta equations for products, coproducts and exponentials,
//! including initial/terminal uniqueness and contextual coproduct eta.
//! Reduction is a bounded procedure; exhaustion is an error, never equality.

use super::{parse_object, Aliases, CategoryDiagnostic, Object};
use crate::syntax::Expr;
use std::collections::{BTreeMap, BTreeSet};

type Result<T> = std::result::Result<T, CategoryDiagnostic>;
type Environment = Vec<(String, Object)>;

const MAX_WORK: usize = 200_000;
const MAX_DEPTH: usize = crate::syntax::MAX_SYNTAX_DEPTH;

fn problem(message: impl AsRef<str>) -> CategoryDiagnostic {
    CategoryDiagnostic::new(format!(
        "categorical type error: {} (docs/CATEGORY.md)",
        message.as_ref()
    ))
}

pub(super) fn is_categorical(expr: &Expr) -> bool {
    matches!(expr, Expr::Call { name, .. } if name == "__")
}

/// Closed core syntax is a scope boundary even before a quoted template's
/// head has been normalized from a symbol list into a call.
pub(crate) fn is_categorical_template(expr: &Expr) -> bool {
    is_categorical(expr)
        || matches!(expr, Expr::Compose(items)
            if matches!(items.first(), Some(Expr::Symbol(name)) if name == "__"))
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Term {
    object: Object,
    form: Form,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Form {
    Bound(usize),
    Unit,
    Text(String),
    Tuple(String, Vec<Term>),
    Project(usize, Box<Term>),
    Mark(String, Box<Term>),
    Unmark(Box<Term>),
    Inject(String, Box<Term>),
    Case(Box<Term>, Vec<(String, Term)>),
    Lambda(Object, Box<Term>),
    Apply(Box<Term>, Box<Term>),
    Absurd(Box<Term>),
}

impl Term {
    fn new(object: Object, form: Form) -> Self {
        Self { object, form }
    }
}

struct Reader {
    aliases: Aliases,
    variables: BTreeMap<String, u32>,
    next: u32,
    work: usize,
}

impl Reader {
    fn new() -> Self {
        Self {
            aliases: Aliases::new(),
            variables: BTreeMap::new(),
            next: 0,
            work: MAX_WORK,
        }
    }

    fn tick(&mut self, depth: usize) -> Result<()> {
        if depth >= MAX_DEPTH {
            return Err(problem(
                "checking or reduction exceeded its work/depth limit",
            ));
        }
        self.spend(1)
    }

    fn spend(&mut self, amount: usize) -> Result<()> {
        self.work = self
            .work
            .checked_sub(amount)
            .ok_or_else(|| problem("checking or reduction exceeded its work/depth limit"))?;
        Ok(())
    }

    fn object_work(&mut self, object: &Object) -> Result<()> {
        self.spend(1)?;
        match object {
            Object::Named(name) => self.spend(name.len().div_ceil(64)),
            Object::Arrow(domain, codomain) => {
                self.object_work(domain)?;
                self.object_work(codomain)
            }
            Object::Product(tag, factors) => {
                self.spend(tag.len().div_ceil(64))?;
                factors.iter().try_for_each(|t| self.object_work(t))
            }
            Object::Tagged(tag, payload) => {
                self.spend(tag.len().div_ceil(64))?;
                self.object_work(payload)
            }
            Object::Coproduct(variants) => variants.iter().try_for_each(|(tag, t)| {
                self.spend(tag.len().div_ceil(64))?;
                self.object_work(t)
            }),
            Object::Unit | Object::Var(_) | Object::Rigid(_) | Object::Error => Ok(()),
        }
    }

    fn term_work(&mut self, term: &Term) -> Result<()> {
        self.object_work(&term.object)?;
        if let Form::Text(text) = &term.form {
            self.spend(text.len().div_ceil(64))?;
        }
        Ok(())
    }

    fn copy_environment(&mut self, env: &Environment) -> Result<Environment> {
        for (name, object) in env {
            self.spend(name.len().div_ceil(64))?;
            self.object_work(object)?;
        }
        Ok(env.clone())
    }

    fn object(&mut self, expr: &Expr) -> Result<Object> {
        let object = parse_object(
            expr,
            &mut self.variables,
            &mut self.next,
            &self.aliases,
            &mut BTreeSet::new(),
        )
        .ok_or_else(|| problem("invalid type expression or type expansion limit exceeded"))?;
        self.object_work(&object)?;
        Ok(object)
    }

    fn expect(actual: &Object, expected: &Object) -> Result<()> {
        if actual == expected {
            return Ok(());
        }
        Err(problem(format!(
            "expected `{}`, found `{}`",
            expected.to_rebis(),
            actual.to_rebis()
        )))
    }

    fn bound(env: &Environment, index: usize) -> Result<Term> {
        let (_, object) = env
            .iter()
            .rev()
            .nth(index)
            .ok_or_else(|| problem("bound variable index is outside its scope"))?;
        Ok(Term::new(object.clone(), Form::Bound(index)))
    }

    #[allow(clippy::too_many_lines)]
    fn term(&mut self, expr: &Expr, env: &Environment, depth: usize) -> Result<Term> {
        self.tick(depth)?;
        let term = match expr {
            Expr::Symbol(name) => {
                let index = env
                    .iter()
                    .rev()
                    .position(|(bound, _)| bound == name)
                    .ok_or_else(|| problem(format!("unbound term `{name}`")))?;
                Self::bound(env, index)
            }
            Expr::Prompt(text) => Ok(Term::new(
                Object::Named("$".into()),
                Form::Text(text.clone()),
            )),
            Expr::Identity => Ok(Term::new(Object::Unit, Form::Unit)),
            Expr::Square { mediator, branches } => {
                let tag = label(mediator)?;
                let terms = branches
                    .iter()
                    .map(|e| self.term(e, env, depth + 1))
                    .collect::<Result<Vec<_>>>()?;
                let object = Object::Product(
                    tag.clone(),
                    terms.iter().map(|t| t.object.clone()).collect(),
                );
                Ok(Term::new(object, Form::Tuple(tag, terms)))
            }
            Expr::Supersede { topic, body } => {
                let tag = label(topic)?;
                let term = self.term(body, env, depth + 1)?;
                Ok(Term::new(
                    Object::Tagged(tag.clone(), Box::new(term.object.clone())),
                    Form::Mark(tag, Box::new(term)),
                ))
            }
            Expr::Call { name, args } => match (name.as_str(), args.as_slice()) {
                (".", []) => Ok(Term::new(Object::Unit, Form::Unit)),
                ("__", [annotation, body]) => {
                    let expected = self.object(annotation)?;
                    let term = self.term(body, env, depth + 1)?;
                    Self::expect(&term.object, &expected)?;
                    Ok(term)
                }
                (".:", [Expr::Symbol(name), annotation, body]) => {
                    let domain = self.object(annotation)?;
                    let mut inner = self.copy_environment(env)?;
                    inner.push((name.clone(), domain.clone()));
                    let body = self.term(body, &inner, depth + 1)?;
                    Ok(Term::new(
                        Object::Arrow(Box::new(domain.clone()), Box::new(body.object.clone())),
                        Form::Lambda(domain, Box::new(body)),
                    ))
                }
                (".::", [function, argument]) => {
                    let function = self.term(function, env, depth + 1)?;
                    let argument = self.term(argument, env, depth + 1)?;
                    let Object::Arrow(domain, codomain) = &function.object else {
                        return Err(problem("application requires a function"));
                    };
                    Self::expect(&argument.object, domain)?;
                    Ok(Term::new(
                        (**codomain).clone(),
                        Form::Apply(Box::new(function), Box::new(argument)),
                    ))
                }
                (".<", [index]) => Self::bound(env, position(index)?),
                (".<", [index, tuple]) => {
                    let index = position(index)?;
                    let tuple = self.term(tuple, env, depth + 1)?;
                    let Object::Product(_, factors) = &tuple.object else {
                        return Err(problem("projection requires a product"));
                    };
                    let object = factors
                        .get(index)
                        .ok_or_else(|| problem("product projection is out of range"))?
                        .clone();
                    Ok(Term::new(object, Form::Project(index, Box::new(tuple))))
                }
                (".>>", [marked]) => {
                    let marked = self.term(marked, env, depth + 1)?;
                    let Object::Tagged(_, payload) = &marked.object else {
                        return Err(problem("unwrapping requires a tagged object"));
                    };
                    Ok(Term::new(
                        (**payload).clone(),
                        Form::Unmark(Box::new(marked)),
                    ))
                }
                (".>", [annotation, tag, payload]) => {
                    let object = self.object(annotation)?;
                    let tag = label(tag)?;
                    let Object::Coproduct(variants) = &object else {
                        return Err(problem("injection requires a coproduct annotation"));
                    };
                    let (_, expected) = variants
                        .iter()
                        .find(|(name, _)| *name == tag)
                        .ok_or_else(|| problem(format!("sum has no variant `{tag}`")))?;
                    let payload = self.term(payload, env, depth + 1)?;
                    Self::expect(&payload.object, expected)?;
                    Ok(Term::new(object, Form::Inject(tag, Box::new(payload))))
                }
                ("..", [subject, branches @ ..]) => {
                    let subject = self.term(subject, env, depth + 1)?;
                    let Object::Coproduct(variants) = &subject.object else {
                        return Err(problem("case analysis requires a coproduct"));
                    };
                    let mut arms = BTreeMap::new();
                    for branch in branches {
                        let Expr::Square { mediator, branches } = branch else {
                            return Err(problem("a case branch is `([Tag] name body)`"));
                        };
                        let tag = label(mediator)?;
                        let [Expr::Symbol(name), body] = branches.as_slice() else {
                            return Err(problem("a case branch needs one binder and one body"));
                        };
                        if arms.insert(tag.clone(), (name, body)).is_some() {
                            return Err(problem(format!("duplicate case branch `{tag}`")));
                        }
                    }
                    let expected: BTreeSet<_> = variants.iter().map(|(tag, _)| tag).collect();
                    if arms.keys().collect::<BTreeSet<_>>() != expected {
                        return Err(problem("inexhaustive or extraneous case branches: tags must match the sum exactly"));
                    }
                    if variants.is_empty() {
                        return Err(problem("eliminate the empty sum with `(.0 TYPE term)`"));
                    }
                    let mut checked: Vec<(String, Term)> = Vec::new();
                    for (tag, payload) in variants {
                        let (name, body) = arms[tag];
                        let mut inner = self.copy_environment(env)?;
                        inner.push((name.clone(), payload.clone()));
                        let term = self.term(body, &inner, depth + 1)?;
                        if let Some((_, first)) = checked.first() {
                            Self::expect(&term.object, &first.object)?;
                        }
                        checked.push((tag.clone(), term));
                    }
                    Ok(Term::new(
                        checked[0].1.object.clone(),
                        Form::Case(Box::new(subject), checked),
                    ))
                }
                (".0", [annotation, impossible]) => {
                    let object = self.object(annotation)?;
                    let impossible = self.term(impossible, env, depth + 1)?;
                    Self::expect(&impossible.object, &Object::Coproduct(Vec::new()))?;
                    Ok(Term::new(object, Form::Absurd(Box::new(impossible))))
                }
                _ => Err(problem(format!(
                    "unknown or malformed core operator `{name}`"
                ))),
            },
            _ => Err(problem(
                "this expression is not a term of the pure categorical core",
            )),
        }?;
        self.term_work(&term)?;
        Ok(term)
    }

    /// Rebuild a term while rewriting de Bruijn indices. Every new node is
    /// charged; substitutions cannot escape the reduction allocation budget.
    fn rewrite(
        &mut self,
        term: &Term,
        mode: Rewrite<'_>,
        binders: usize,
        depth: usize,
    ) -> Result<Term> {
        self.tick(depth)?;
        self.term_work(term)?;
        if let Form::Bound(index) = term.form {
            let index = match mode {
                Rewrite::Shift(amount) if index >= binders => index
                    .checked_add(amount)
                    .ok_or_else(|| problem("bound variable index overflow"))?,
                Rewrite::Replace {
                    index: target,
                    value,
                    ..
                } if index == target + binders => {
                    return self.rewrite(value, Rewrite::Shift(binders), 0, depth + 1);
                }
                Rewrite::Replace {
                    index: target,
                    remove: true,
                    ..
                } if index > target + binders => index - 1,
                _ => index,
            };
            return Ok(Term::new(term.object.clone(), Form::Bound(index)));
        }
        self.map_children(term, |reader, child, bound| {
            reader.rewrite(child, mode, binders + bound, depth + 1)
        })
    }

    fn map_children(
        &mut self,
        term: &Term,
        mut map: impl FnMut(&mut Self, &Term, usize) -> Result<Term>,
    ) -> Result<Term> {
        let form = match &term.form {
            Form::Bound(index) => Form::Bound(*index),
            Form::Unit => Form::Unit,
            Form::Text(text) => Form::Text(text.clone()),
            Form::Tuple(tag, items) => Form::Tuple(
                tag.clone(),
                items
                    .iter()
                    .map(|t| map(self, t, 0))
                    .collect::<Result<_>>()?,
            ),
            Form::Project(index, tuple) => Form::Project(*index, Box::new(map(self, tuple, 0)?)),
            Form::Mark(tag, inner) => Form::Mark(tag.clone(), Box::new(map(self, inner, 0)?)),
            Form::Unmark(inner) => Form::Unmark(Box::new(map(self, inner, 0)?)),
            Form::Inject(tag, inner) => Form::Inject(tag.clone(), Box::new(map(self, inner, 0)?)),
            Form::Case(subject, branches) => Form::Case(
                Box::new(map(self, subject, 0)?),
                branches
                    .iter()
                    .map(|(tag, body)| Ok((tag.clone(), map(self, body, 1)?)))
                    .collect::<Result<_>>()?,
            ),
            Form::Lambda(domain, body) => {
                Form::Lambda(domain.clone(), Box::new(map(self, body, 1)?))
            }
            Form::Apply(f, x) => {
                Form::Apply(Box::new(map(self, f, 0)?), Box::new(map(self, x, 0)?))
            }
            Form::Absurd(inner) => Form::Absurd(Box::new(map(self, inner, 0)?)),
        };
        Ok(Term::new(term.object.clone(), form))
    }

    fn substitute(&mut self, body: &Term, value: &Term, depth: usize) -> Result<Term> {
        self.rewrite(
            body,
            Rewrite::Replace {
                index: 0,
                value,
                remove: true,
            },
            0,
            depth,
        )
    }

    fn normal(&mut self, term: &Term, depth: usize) -> Result<Term> {
        self.tick(depth)?;
        self.term_work(term)?;
        let term = self.map_children(term, |r, t, _| r.normal(t, depth + 1))?;
        let reduced = match &term.form {
            Form::Apply(function, argument) => match &function.form {
                Form::Lambda(_, body) => Some(self.substitute(body, argument, depth + 1)?),
                _ => None,
            },
            Form::Project(index, tuple) => match &tuple.form {
                Form::Tuple(_, items) => Some(items[*index].clone()),
                _ => None,
            },
            Form::Unmark(marked) => match &marked.form {
                Form::Mark(_, payload) => Some((**payload).clone()),
                _ => None,
            },
            Form::Mark(_, payload) => match &payload.form {
                Form::Unmark(original) if original.object == term.object => Some((**original).clone()),
                _ => None,
            },
            Form::Case(subject, branches) => match &subject.form {
                Form::Inject(tag, value) => {
                    let (_, body) = branches.iter().find(|(name, _)| name == tag)
                        .ok_or_else(|| problem("invalid checked case representation"))?;
                    Some(self.substitute(body, value, depth + 1)?)
                }
                _ if branches.iter().all(|(tag, body)| {
                    body.object == subject.object && matches!(&body.form,
                        Form::Inject(name, payload) if name == tag && payload.form == Form::Bound(0))
                }) => Some((**subject).clone()),
                _ => None,
            },
            Form::Lambda(_, body) => match &body.form {
                Form::Apply(function, argument) if argument.form == Form::Bound(0) && !uses(function, 0) => {
                    Some(self.substitute(function, &Term::new(Object::Unit, Form::Unit), depth + 1)?)
                }
                _ => None,
            },
            Form::Tuple(_, items) => {
                let original = items.first().and_then(|t| match &t.form {
                    Form::Project(0, tuple) => Some(tuple), _ => None,
                });
                original.filter(|tuple| tuple.object == term.object && items.iter().enumerate().all(|(i, t)| {
                    matches!(&t.form, Form::Project(index, other) if *index == i && other == *tuple)
                })).map(|t| (**t).clone())
            }
            _ => None,
        };
        match reduced {
            Some(next) => self.normal(&next, depth + 1),
            None => Ok(term),
        }
    }

    fn axiom(
        &mut self,
        left: &Term,
        right: &Term,
        env: &Environment,
        depth: usize,
    ) -> Result<bool> {
        if left.object == Object::Unit
            || env.iter().any(|(_, t)| *t == Object::Coproduct(Vec::new()))
        {
            return Ok(true);
        }
        if self.normal(left, depth + 1)? == self.normal(right, depth + 1)? {
            return Ok(true);
        }
        // Contextual sum eta: t[z] = case z { tag x => t[inj(tag,x)] }.
        // This is the coproduct's universal property in arbitrary contexts,
        // and supplies the commuting conversions missing from plain sum eta.
        for (plain, split) in [(left, right), (right, left)] {
            let Form::Case(subject, branches) = &split.form else {
                continue;
            };
            let Form::Bound(index) = subject.form else {
                continue;
            };
            let Object::Coproduct(variants) = &subject.object else {
                continue;
            };
            let lifted = self.rewrite(plain, Rewrite::Shift(1), 0, depth + 1)?;
            let mut agrees = true;
            for ((tag, body), (_, payload)) in branches.iter().zip(variants) {
                let injected = Term::new(
                    subject.object.clone(),
                    Form::Inject(
                        tag.clone(),
                        Box::new(Term::new(payload.clone(), Form::Bound(0))),
                    ),
                );
                let replaced = self.rewrite(
                    &lifted,
                    Rewrite::Replace {
                        index: index + 1,
                        value: &injected,
                        remove: false,
                    },
                    0,
                    depth + 1,
                )?;
                if self.normal(&replaced, depth + 1)? != self.normal(body, depth + 1)? {
                    agrees = false;
                    break;
                }
            }
            if agrees {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn proof(
        &mut self,
        left: &Term,
        right: &Term,
        proof: &Expr,
        env: &Environment,
        depth: usize,
    ) -> Result<()> {
        self.tick(depth)?;
        Self::expect(&left.object, &right.object)?;
        let (name, args) = match proof {
            Expr::Identity => (".", &[][..]),
            Expr::Call { name, args } => (name.as_str(), args.as_slice()),
            _ => return Err(problem("malformed equality certificate")),
        };
        match (name, args) {
            (".", []) if left == right => Ok(()),
            ("..", []) if self.axiom(left, right, env, depth + 1)? => Ok(()),
            (".<", [proof]) => self.proof(right, left, proof, env, depth + 1),
            (".>", [middle, first, second]) => {
                let middle = self.term(middle, env, depth + 1)?;
                self.proof(left, &middle, first, env, depth + 1)?;
                self.proof(&middle, right, second, env, depth + 1)
            }
            (".", proofs) => {
                let children = congruent_children(left, right)?;
                if children.len() != proofs.len() {
                    return Err(problem("congruence certificate has the wrong arity"));
                }
                for ((left, right, binder), proof) in children.into_iter().zip(proofs) {
                    let mut inner = self.copy_environment(env)?;
                    if let Some(object) = binder {
                        inner.push((String::new(), object));
                    }
                    self.proof(left, right, proof, &inner, depth + 1)?;
                }
                Ok(())
            }
            _ => Err(problem(
                "equality certificate does not establish the stated equation",
            )),
        }
    }

    fn checked(&mut self, expr: &Expr) -> Result<Term> {
        let Expr::Call { name, args } = expr else {
            return Err(problem("expected `(__ TYPE term)`"));
        };
        if name != "__" {
            return Err(problem("expected `(__ TYPE term)`"));
        }
        match args.as_slice() {
            [annotation, body] => {
                let expected = self.object(annotation)?;
                let term = self.term(body, &Vec::new(), 0)?;
                Self::expect(&term.object, &expected)?;
                Ok(term)
            }
            [annotation, left, right, proof] => {
                let expected = self.object(annotation)?;
                let left = self.term(left, &Vec::new(), 0)?;
                let right = self.term(right, &Vec::new(), 0)?;
                Self::expect(&left.object, &expected)?;
                Self::expect(&right.object, &expected)?;
                self.proof(&left, &right, proof, &Vec::new(), 0)?;
                Ok(Term::new(Object::Unit, Form::Unit))
            }
            _ => Err(problem(
                "`__` takes TYPE term, or TYPE left right certificate",
            )),
        }
    }
}

#[derive(Clone, Copy)]
enum Rewrite<'a> {
    Shift(usize),
    Replace {
        index: usize,
        value: &'a Term,
        remove: bool,
    },
}

fn uses(term: &Term, index: usize) -> bool {
    match &term.form {
        Form::Bound(found) => *found == index,
        Form::Unit | Form::Text(_) => false,
        Form::Tuple(_, items) => items.iter().any(|t| uses(t, index)),
        Form::Project(_, t)
        | Form::Mark(_, t)
        | Form::Unmark(t)
        | Form::Inject(_, t)
        | Form::Absurd(t) => uses(t, index),
        Form::Lambda(_, body) => uses(body, index + 1),
        Form::Apply(f, x) => uses(f, index) || uses(x, index),
        Form::Case(subject, branches) => {
            uses(subject, index) || branches.iter().any(|(_, body)| uses(body, index + 1))
        }
    }
}

type Congruence<'a> = Vec<(&'a Term, &'a Term, Option<Object>)>;

fn congruent_children<'a>(left: &'a Term, right: &'a Term) -> Result<Congruence<'a>> {
    let children = match (&left.form, &right.form) {
        (Form::Lambda(a, l), Form::Lambda(b, r)) if a == b => {
            vec![(l.as_ref(), r.as_ref(), Some(a.clone()))]
        }
        (Form::Tuple(a, l), Form::Tuple(b, r)) if a == b && l.len() == r.len() => {
            l.iter().zip(r).map(|(l, r)| (l, r, None)).collect()
        }
        (Form::Apply(lf, lx), Form::Apply(rf, rx)) => vec![
            (lf.as_ref(), rf.as_ref(), None),
            (lx.as_ref(), rx.as_ref(), None),
        ],
        (Form::Project(i, l), Form::Project(j, r)) if i == j => {
            vec![(l.as_ref(), r.as_ref(), None)]
        }
        (Form::Mark(a, l), Form::Mark(b, r)) | (Form::Inject(a, l), Form::Inject(b, r))
            if a == b =>
        {
            vec![(l.as_ref(), r.as_ref(), None)]
        }
        (Form::Unmark(l), Form::Unmark(r)) | (Form::Absurd(l), Form::Absurd(r)) => {
            vec![(l.as_ref(), r.as_ref(), None)]
        }
        (Form::Case(ls, lb), Form::Case(rs, rb)) if ls.object == rs.object => {
            let Object::Coproduct(variants) = &ls.object else {
                return Err(problem("invalid case certificate"));
            };
            let mut children = vec![(ls.as_ref(), rs.as_ref(), None)];
            for (((lt, l), (rt, r)), (tag, object)) in lb.iter().zip(rb).zip(variants) {
                if lt != rt || lt != tag {
                    return Err(problem("case congruence must preserve tags"));
                }
                children.push((l, r, Some(object.clone())));
            }
            children
        }
        _ => return Err(problem("congruence requires the same term constructor")),
    };
    Ok(children)
}

fn label(expr: &Expr) -> Result<String> {
    match expr {
        Expr::Symbol(name) | Expr::Prompt(name) => Ok(name.clone()),
        _ => Err(problem("expected a tag name")),
    }
}

fn position(expr: &Expr) -> Result<usize> {
    let Expr::Symbol(index) = expr else {
        return Err(problem("expected a nonnegative index"));
    };
    if index.is_empty() || !index.bytes().all(|c| c.is_ascii_digit()) {
        return Err(problem("expected a nonnegative index"));
    }
    index.parse().map_err(|_| problem("index is out of range"))
}

fn call(name: &str, args: Vec<Expr>) -> Expr {
    Expr::Call {
        name: name.into(),
        args,
    }
}

fn object_source(object: &Object) -> Result<Expr> {
    if let Object::Named(name) = object {
        return Ok(Expr::Symbol(name.clone()));
    }
    crate::syntax::parse(&object.to_rebis()).map_err(|_| problem("type could not be rendered"))
}

fn source(term: &Term, depth: usize) -> Result<Expr> {
    if depth >= MAX_DEPTH {
        return Err(problem("normal form exceeds the source depth limit"));
    }
    Ok(match &term.form {
        Form::Bound(index) => {
            let binder = depth
                .checked_sub(index + 1)
                .ok_or_else(|| problem("normal form has an unbound index"))?;
            Expr::Symbol(format!("v{binder}"))
        }
        Form::Unit => call(".", Vec::new()),
        Form::Text(text) => Expr::Prompt(text.clone()),
        Form::Tuple(tag, items) => Expr::Square {
            mediator: Box::new(Expr::Prompt(tag.clone())),
            branches: items
                .iter()
                .map(|t| source(t, depth))
                .collect::<Result<_>>()?,
        },
        Form::Project(index, tuple) => call(
            ".<",
            vec![Expr::Symbol(index.to_string()), source(tuple, depth)?],
        ),
        Form::Mark(tag, payload) => Expr::Supersede {
            topic: Box::new(Expr::Prompt(tag.clone())),
            body: Box::new(source(payload, depth)?),
        },
        Form::Unmark(payload) => call(".>>", vec![source(payload, depth)?]),
        Form::Inject(tag, payload) => call(
            ".>",
            vec![
                object_source(&term.object)?,
                Expr::Prompt(tag.clone()),
                source(payload, depth)?,
            ],
        ),
        Form::Lambda(domain, body) => call(
            ".:",
            vec![
                Expr::Symbol(format!("v{depth}")),
                object_source(domain)?,
                source(body, depth + 1)?,
            ],
        ),
        Form::Apply(f, x) => call(".::", vec![source(f, depth)?, source(x, depth)?]),
        Form::Absurd(t) => call(".0", vec![object_source(&term.object)?, source(t, depth)?]),
        Form::Case(subject, branches) => {
            let mut args = vec![source(subject, depth)?];
            for (tag, body) in branches {
                args.push(Expr::Square {
                    mediator: Box::new(Expr::Prompt(tag.clone())),
                    branches: vec![Expr::Symbol(format!("v{depth}")), source(body, depth + 1)?],
                });
            }
            call("..", args)
        }
    })
}

/// Check a closed `(__ TYPE term)` or `(__ TYPE left right certificate)`.
///
/// Every term is explicitly typed. Type variables are parametric constants
/// during checking; no unknown host value can discharge an obligation.
/// Proof forms return the unit object only after validating the certificate.
///
/// # Errors
/// Returns a diagnostic for malformed syntax, an unbound name, an invalid
/// type or proof, or exhausted checking/reduction limits.
pub fn check_categorical(expr: &Expr) -> Result<Object> {
    Reader::new().checked(expr).map(|term| term.object)
}

pub(super) fn check_with_aliases(expr: &Expr, aliases: &Aliases) -> Result<Object> {
    let mut reader = Reader::new();
    reader.aliases.clone_from(aliases);
    reader.checked(expr).map(|term| term.object)
}

/// Check and reduce a pure categorical expression, returning typed syntax.
///
/// This executes no models, host functions, or I/O. Exhausted reduction limits
/// produce a diagnostic. The result is a self-contained `(__ TYPE normal)`
/// expression that can be checked and reduced again without losing its type.
///
/// # Errors
/// Returns a diagnostic if checking fails, reduction exceeds its limits,
/// or the normal form cannot be represented within the source limits.
pub fn normalize_categorical(expr: &Expr) -> Result<Expr> {
    normalize_with_aliases(expr, &Aliases::new())
}

pub(crate) fn normalize_with_aliases(expr: &Expr, aliases: &Aliases) -> Result<Expr> {
    let mut reader = Reader::new();
    reader.aliases.clone_from(aliases);
    let term = reader.checked(expr)?;
    let normal = reader.normal(&term, 0)?;
    Reader::expect(&normal.object, &term.object)?;
    let result = call(
        "__",
        vec![object_source(&normal.object)?, source(&normal, 0)?],
    );
    // Serialization must preserve binding, type, and the parser's own bounds.
    let encoded = crate::syntax::format(&result);
    let parsed =
        crate::syntax::parse(&encoded).map_err(|_| problem("normal form exceeds source limits"))?;
    check_categorical(&parsed)?;
    Ok(parsed)
}
