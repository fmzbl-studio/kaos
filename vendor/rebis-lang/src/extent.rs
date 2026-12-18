//! Extent: what it means for a quantity to be many.
//!
//! The numeric plane's rule has always been that an operator means whatever its
//! abstract sense becomes when the values are quantities. Linear algebra is that
//! same sentence with one word changed: when a quantity is *many* quantities,
//! `$` adds them side by side, `[product]` contracts them, and `[reciprocal]` —
//! still the inverse under the plane's multiplication — is the inverse of a
//! matrix, because that is what the plane's multiplication now is.
//!
//! So the language gains no glyph here either. It gains one shape for a value:
//!
//! ```text
//! an extent := one quantity | many extents
//! ```
//!
//! and the written form was already there, because a quoted group is already a
//! list. `'(1 2 3)` is a vector, `'('(1 2) '(3 4))` is a matrix, and the quote
//! is what distinguishes both from `(1 2 3)`, which is a sequence answering its
//! last — exactly the distinction the syntax plane already draws.
//!
//! # Why the asymmetries are the right ones
//!
//! `[product]` scales an extent by a lone quantity; `$` refuses to add one to
//! it. That is not an oversight and it is not convenience: scalar
//! multiplication is part of what a vector space *is*, and adding a scalar to a
//! vector is not an operation of the structure at all. A program that wants
//! every entry raised by ten is asking for a framing, and `+` already reaches
//! every quantity written inside its scope.
//!
//! # Exact, or refused
//!
//! Everything here is the plane's own arithmetic, so a determinant is exactly
//! zero or exactly not, a solved system is the answer rather than a residual,
//! and an inverse has no condition number because nothing was ever rounded.
//! What that costs is room: elimination multiplies numerators together, and
//! `i128` is finite, so a large or badly scaled matrix ends in an overflow
//! diagnostic rather than in a wrong answer quietly carried forward. That is
//! the same trade the plane made when it refused floats.
//!
//! Eigenvalues are absent for the reason `[abs]` sometimes refuses: the roots
//! of a characteristic polynomial are irrational in general, and a plane that
//! will not invent a square root will not invent those either.

use std::fmt;

use crate::number::{Number, NumberError};
use crate::syntax::Expr;

/// A quantity, or many of them under one name.
///
/// Recursive rather than a shape and a flat buffer, because that is what the
/// written form is: a list whose elements may themselves be lists. Depth beyond
/// a matrix parses, holds, and takes every entrywise operator; the operations
/// that need rows and columns say so when there is a third axis.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Extent {
    /// One quantity — everything the plane held before this existed.
    One(Number),
    /// Many, in written order.
    Many(Vec<Extent>),
}

/// The largest identity a program may ask for.
///
/// `([identity] n)` is the one form here that conjures entries out of a
/// number, so it is the one that could be asked for a hundred million of them.
/// A bound is a budget, and this plane is the part of the language where a cost
/// is supposed to be readable off the page.
pub const LARGEST_IDENTITY: usize = 256;

impl Extent {
    /// One quantity as an extent.
    #[must_use]
    pub const fn one(value: Number) -> Extent {
        Extent::One(value)
    }

    /// A whole number as an extent — the common literal.
    #[must_use]
    pub const fn integer(value: i128) -> Extent {
        Extent::One(Number::integer(value))
    }

    /// Is this a lone quantity?
    #[must_use]
    pub const fn is_one(&self) -> bool {
        matches!(self, Extent::One(_))
    }

    /// The lone quantity this is, or a diagnostic naming what wanted one.
    ///
    /// Every seam back into the rest of the runtime goes through here: a gate
    /// reads one decision, a regime is one modulus, a framing shifts by one
    /// amount. None of them has a reading over many, and answering the first
    /// entry would be a wrong answer in the shape of a right one.
    /// # Errors
    ///
    /// When this is many.
    pub fn number(&self, what: &str) -> Result<Number, NumberError> {
        match self {
            Extent::One(value) => Ok(*value),
            Extent::Many(_) => Err(format!("{what} needs one quantity, and {self} is many")),
        }
    }

    /// The shape, outermost first: `[]` for a quantity, `[3]` for a vector of
    /// three, `[2 3]` for two rows of three.
    ///
    /// Rectangular or refused. A ragged list is a perfectly good value — it is
    /// just a list — but it is not a thing with a width, and every operation
    /// that asks for its shape is about to index it.
    /// # Errors
    ///
    /// When two elements of the same level have different shapes.
    pub fn shape(&self) -> Result<Vec<usize>, NumberError> {
        match self {
            Extent::One(_) => Ok(Vec::new()),
            Extent::Many(items) => {
                let mut inner: Option<Vec<usize>> = None;
                for item in items {
                    let found = item.shape()?;
                    match &inner {
                        None => inner = Some(found),
                        Some(first) if *first != found => {
                            return Err(format!(
                                "{self} is ragged — {} beside {}, and a shape needs one width",
                                shape_text(first),
                                shape_text(&found)
                            ))
                        }
                        Some(_) => {}
                    }
                }
                let mut shape = vec![items.len()];
                shape.extend(inner.unwrap_or_default());
                Ok(shape)
            }
        }
    }

    /// How many axes this has: `0` for a quantity, `1` for a vector, `2` for a
    /// matrix.
    /// # Errors
    ///
    /// When the extent is ragged.
    pub fn axes(&self) -> Result<usize, NumberError> {
        Ok(self.shape()?.len())
    }

    /// How many elements at the outermost level — entries of a vector, rows of
    /// a matrix. One quantity is one thing, so it counts as one.
    #[must_use]
    pub fn width(&self) -> usize {
        match self {
            Extent::One(_) => 1,
            Extent::Many(items) => items.len(),
        }
    }

    /// The entries, when this is a vector.
    /// # Errors
    ///
    /// When it is not one.
    pub fn entries(&self, what: &str) -> Result<Vec<Number>, NumberError> {
        match self {
            Extent::Many(items) if items.iter().all(Extent::is_one) => Ok(items
                .iter()
                .map(|item| match item {
                    Extent::One(value) => *value,
                    Extent::Many(_) => unreachable!("guarded above"),
                })
                .collect()),
            other => Err(format!("{what} needs a vector, and {other} is not one")),
        }
    }

    /// The rows, when this is a matrix.
    /// # Errors
    ///
    /// When it is not one, or is ragged.
    pub fn rows(&self, what: &str) -> Result<Vec<Vec<Number>>, NumberError> {
        match self {
            Extent::Many(items) => {
                let mut rows = Vec::with_capacity(items.len());
                for item in items {
                    if item.is_one() {
                        // A vector where a matrix was wanted, which is the
                        // common slip and has a one-character fix: a vector
                        // wrapped in a list is a matrix of one row, and which
                        // one row it is — lying down or standing up — is the
                        // thing the caller has to say.
                        return Err(format!(
                            "{what} needs a matrix — a list of rows — and {self} is a \
                             vector; `'({self})` is that vector as one row, and \
                             `[transpose]` stands it up"
                        ));
                    }
                    rows.push(item.entries(what)?);
                }
                let width = rows.first().map_or(0, Vec::len);
                if rows.iter().any(|row| row.len() != width) {
                    return Err(format!(
                        "{what} needs rows of one width, and {self} is ragged"
                    ));
                }
                Ok(rows)
            }
            other @ Extent::One(_) => Err(format!("{what} needs a matrix, and {other} is not one")),
        }
    }

    /// A matrix from rows, without checking widths the caller already knows.
    #[must_use]
    pub fn from_rows(rows: Vec<Vec<Number>>) -> Extent {
        Extent::Many(
            rows.into_iter()
                .map(|row| Extent::Many(row.into_iter().map(Extent::One).collect()))
                .collect(),
        )
    }

    /// A vector from quantities.
    #[must_use]
    pub fn from_entries(entries: Vec<Number>) -> Extent {
        Extent::Many(entries.into_iter().map(Extent::One).collect())
    }

    /// This extent with `change` applied to every quantity in it.
    ///
    /// The shape of every entrywise operator here — negation, the conjugate,
    /// the parts, a regime, a rounding. Each of them is a statement about a
    /// quantity and says nothing about arrangement, so each reaches the leaves
    /// and leaves the arrangement alone.
    /// # Errors
    ///
    /// Whatever `change` refuses.
    pub fn map(
        &self,
        change: &impl Fn(Number) -> Result<Number, NumberError>,
    ) -> Result<Extent, NumberError> {
        match self {
            Extent::One(value) => Ok(Extent::One(change(*value)?)),
            Extent::Many(items) => {
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    out.push(item.map(change)?);
                }
                Ok(Extent::Many(out))
            }
        }
    }

    /// Two extents of the same shape, quantity by quantity.
    /// # Errors
    ///
    /// When the shapes differ, or `join` refuses.
    pub fn zip(
        &self,
        other: &Extent,
        what: &str,
        join: &impl Fn(Number, Number) -> Result<Number, NumberError>,
    ) -> Result<Extent, NumberError> {
        match (self, other) {
            (Extent::One(left), Extent::One(right)) => Ok(Extent::One(join(*left, *right)?)),
            (Extent::Many(left), Extent::Many(right)) if left.len() == right.len() => {
                let mut out = Vec::with_capacity(left.len());
                for (left, right) in left.iter().zip(right) {
                    out.push(left.zip(right, what, join)?);
                }
                Ok(Extent::Many(out))
            }
            (left, right) => Err(format!(
                "{what} needs one shape on both sides: {} against {}{}",
                shape_of(left),
                shape_of(right),
                if left.is_one() || right.is_one() {
                    " — a lone quantity scales with `[product]` and shifts with `+`"
                } else {
                    ""
                }
            )),
        }
    }

    /// `a + b` — the plane's monoid operation, side by side.
    /// # Errors
    ///
    /// When the shapes differ, or a sum overflows.
    pub fn add(&self, other: &Extent) -> Result<Extent, NumberError> {
        self.zip(other, "an assembly", &|left, right| left.add(right))
    }

    /// `^a` — negation, and still an involution however many entries it has.
    #[must_use]
    pub fn negated(&self) -> Extent {
        match self {
            Extent::One(value) => Extent::One(value.negated()),
            Extent::Many(items) => Extent::Many(items.iter().map(Extent::negated).collect()),
        }
    }

    /// The product: scaling, the inner product, an image, a composition.
    ///
    /// One rule underneath all four — contract the last axis of the left
    /// against the first of the right, and a lone quantity has no axes to
    /// contract, so it distributes. That is why `[product]` needs no companion
    /// name for matrices: they were always the same operation, and the plane
    /// only ever knew the one-by-one case of it.
    /// # Errors
    ///
    /// When the inner dimensions disagree, when either side has a third axis,
    /// or when the arithmetic overflows.
    pub fn product(&self, other: &Extent) -> Result<Extent, NumberError> {
        match (self, other) {
            (Extent::One(left), Extent::One(right)) => Ok(Extent::One(left.multiply(*right)?)),
            (Extent::One(scale), many) | (many, Extent::One(scale)) => {
                many.map(&|value| value.multiply(*scale))
            }
            (left, right) => left.contract(right),
        }
    }

    /// The many-against-many half of [`Extent::product`].
    fn contract(&self, other: &Extent) -> Result<Extent, NumberError> {
        let (left, right) = (self.shape()?, other.shape()?);
        match (left.as_slice(), right.as_slice()) {
            // A vector against a vector: the inner product, and the answer has
            // no axes left. Bilinear rather than Hermitian — nothing is
            // conjugated on the way through, which is what makes `([product] v
            // v)` a quadratic form and `[norm]` the size.
            ([n], [m]) if n == m => {
                let (left, right) = (self.entries("a product")?, other.entries("a product")?);
                Ok(Extent::One(dot(&left, &right)?))
            }
            // A vector meets a matrix as a row; a matrix meets a vector as a
            // column. The written form does not distinguish the two, and it
            // does not need to: the side it sits on already says which it is.
            ([n], [rows, _]) if n == rows => {
                let left = self.entries("a product")?;
                let right = other.rows("a product")?;
                let width = right.first().map_or(0, Vec::len);
                let mut out = Vec::with_capacity(width);
                for column in 0..width {
                    let column: Vec<Number> = right.iter().map(|row| row[column]).collect();
                    out.push(dot(&left, &column)?);
                }
                Ok(Extent::from_entries(out))
            }
            ([_, columns], [n]) if columns == n => {
                let left = self.rows("a product")?;
                let right = other.entries("a product")?;
                let mut out = Vec::with_capacity(left.len());
                for row in &left {
                    out.push(dot(row, &right)?);
                }
                Ok(Extent::from_entries(out))
            }
            ([_, columns], [rows, _]) if columns == rows => {
                let left = self.rows("a product")?;
                let right = other.rows("a product")?;
                let width = right.first().map_or(0, Vec::len);
                let mut out = Vec::with_capacity(left.len());
                for row in &left {
                    let mut made = Vec::with_capacity(width);
                    for column in 0..width {
                        let column: Vec<Number> = right.iter().map(|row| row[column]).collect();
                        made.push(dot(row, &column)?);
                    }
                    out.push(made);
                }
                Ok(Extent::from_rows(out))
            }
            (left, right) if left.len() > 2 || right.len() > 2 => Err(format!(
                "a product has rows and columns and no third axis: {} against {}",
                shape_text(left),
                shape_text(right)
            )),
            (left, right) => Err(format!(
                "a product contracts the last axis of the left against the first of the \
                 right, and {} does not meet {}",
                shape_text(left),
                shape_text(right)
            )),
        }
    }

    /// Reflected across the diagonal: rows become columns.
    ///
    /// The adjoint is this and `[conjugate]` together, in either order —
    /// `[transpose]` reflects the arrangement, `[conjugate]` reflects each
    /// quantity, and the two reflections are about different things.
    /// # Errors
    ///
    /// When this is not a matrix.
    pub fn transposed(&self) -> Result<Extent, NumberError> {
        let rows = self.rows("a transpose")?;
        let width = rows.first().map_or(0, Vec::len);
        let mut out = Vec::with_capacity(width);
        for column in 0..width {
            out.push(rows.iter().map(|row| row[column]).collect());
        }
        Ok(Extent::from_rows(out))
    }

    /// The sum of every entry's own norm — `a² + b²` summed over the leaves.
    ///
    /// Exact for anything the plane can hold, flat even when the entries are
    /// turned, and defined at every depth, which is why `[abs]` can point here
    /// when its own root is irrational.
    /// # Errors
    ///
    /// When the arithmetic overflows.
    pub fn norm(&self) -> Result<Number, NumberError> {
        match self {
            Extent::One(value) => value.norm(),
            Extent::Many(items) => items
                .iter()
                .try_fold(Number::ZERO, |total, item| total.add(item.norm()?)),
        }
    }

    /// The size: the square root of the norm, when it is exact.
    /// # Errors
    ///
    /// When the root is irrational, which the diagnostic says.
    pub fn magnitude(&self) -> Result<Extent, NumberError> {
        match self {
            Extent::One(value) => Ok(Extent::One(value.magnitude()?)),
            many @ Extent::Many(_) => {
                let norm = many.norm()?;
                norm.root().map(Extent::One).map_err(|_| {
                    format!(
                        "the size of {many} is not exact — its norm is {norm}, whose square \
                         root is irrational; `[norm]` is the size that always is"
                    )
                })
            }
        }
    }

    /// The inverse under the plane's multiplication.
    ///
    /// For one quantity that is `1/a`; for a square matrix it is the matrix
    /// whose product with this one is the identity. One name, because it is one
    /// idea: the thing that undoes `[product]`, whatever `[product]` currently
    /// means.
    /// # Errors
    ///
    /// When the matrix is not square, is singular, or the elimination
    /// overflows.
    pub fn reciprocal(&self) -> Result<Extent, NumberError> {
        match self {
            Extent::One(value) => Ok(Extent::One(value.reciprocal()?)),
            many @ Extent::Many(_) => {
                let rows = many.rows("an inverse")?;
                let size = rows.len();
                if rows.first().map_or(0, Vec::len) != size {
                    return Err(format!(
                        "an inverse needs a square matrix, and {} is not square",
                        shape_of(many)
                    ));
                }
                many.solve(&Extent::identity(size)?)
            }
        }
    }

    /// The determinant — exactly zero, or exactly not.
    ///
    /// Forward elimination with the first usable pivot rather than the largest
    /// one: pivoting for magnitude is a defence against rounding, and there is
    /// no rounding here to defend against.
    /// # Errors
    ///
    /// When the matrix is not square, or the elimination overflows.
    pub fn determinant(&self) -> Result<Number, NumberError> {
        let mut rows = self.rows("a determinant")?;
        let size = rows.len();
        if rows.first().map_or(0, Vec::len) != size {
            return Err(format!(
                "a determinant needs a square matrix, and {} is not square",
                shape_of(self)
            ));
        }
        let mut answer = Number::ONE;
        for column in 0..size {
            let Some(found) = (column..size).find(|row| rows[*row][column] != Number::ZERO) else {
                // A column with nothing left in it is a dependent column, and a
                // matrix with one has determinant zero exactly.
                return Ok(Number::ZERO);
            };
            if found != column {
                rows.swap(found, column);
                answer = answer.negated();
            }
            let pivot = rows[column][column];
            answer = answer.multiply(pivot)?;
            let inverse = pivot.reciprocal()?;
            for row in column + 1..size {
                let factor = rows[row][column].multiply(inverse)?;
                if factor == Number::ZERO {
                    continue;
                }
                let (head, tail) = rows.split_at_mut(row);
                for (cell, pivot_cell) in tail[0][column..].iter_mut().zip(&head[column][column..])
                {
                    *cell = cell.add(factor.multiply(*pivot_cell)?.negated())?;
                }
            }
        }
        Ok(answer)
    }

    /// How many independent rows there are.
    ///
    /// The one reading that says *why* a system has no unique answer, which is
    /// the question a program asks immediately after `[solve]` refuses.
    /// # Errors
    ///
    /// When this is not a matrix, or the elimination overflows.
    pub fn rank(&self) -> Result<usize, NumberError> {
        let rows = self.rows("a rank")?;
        let width = rows.first().map_or(0, Vec::len);
        Ok(reduce(rows, width)?.1.len())
    }

    /// The `x` with `a·x = b`, exactly.
    ///
    /// The reason this plane refused floats, arriving at its use: a solved
    /// system here is the answer rather than an approximation of one, and a
    /// singular matrix is refused rather than producing an enormous vector that
    /// looks like a result.
    ///
    /// The right-hand side may be a vector or a matrix, and the answer takes
    /// the same shape — solving several systems against one matrix costs one
    /// elimination, which is also how [`Extent::reciprocal`] is built.
    /// # Errors
    ///
    /// When this is not square, when the sides disagree in height, when the
    /// matrix is singular, or when the elimination overflows.
    pub fn solve(&self, target: &Extent) -> Result<Extent, NumberError> {
        let rows = self.rows("a solve")?;
        let size = rows.len();
        if rows.first().map_or(0, Vec::len) != size {
            return Err(format!(
                "a solve needs a square matrix on the left, and {} is not square",
                shape_of(self)
            ));
        }
        let vector = target.axes()? == 1;
        let right = if vector {
            target
                .entries("a solve")?
                .into_iter()
                .map(|value| vec![value])
                .collect()
        } else {
            target.rows("a solve")?
        };
        if right.len() != size {
            return Err(format!(
                "a solve needs the same height on both sides: {} against {}",
                shape_of(self),
                shape_of(target)
            ));
        }
        let width = right.first().map_or(0, Vec::len);
        let augmented: Vec<Vec<Number>> = rows
            .into_iter()
            .zip(right)
            .map(|(mut row, extra)| {
                row.extend(extra);
                row
            })
            .collect();
        let (reduced, pivots) = reduce(augmented, size)?;
        if pivots.len() != size {
            return Err(format!(
                "{} is singular — its rank is {}, so a·x = b has no single answer; \
                 `[rank]` and `[determinant]` say why",
                shape_of(self),
                pivots.len()
            ));
        }
        let answer: Vec<Vec<Number>> = reduced
            .into_iter()
            .map(|row| row[size..size + width].to_vec())
            .collect();
        Ok(if vector {
            Extent::from_entries(answer.into_iter().map(|row| row[0]).collect())
        } else {
            Extent::from_rows(answer)
        })
    }

    /// The `n`-by-`n` identity — the unit of [`Extent::product`].
    /// # Errors
    ///
    /// When `n` is zero or larger than [`LARGEST_IDENTITY`].
    pub fn identity(size: usize) -> Result<Extent, NumberError> {
        if size == 0 {
            return Err("an identity has at least one row".to_string());
        }
        if size > LARGEST_IDENTITY {
            return Err(format!(
                "an identity of {size} is larger than this plane will conjure — \
                 {LARGEST_IDENTITY} is the bound"
            ));
        }
        let mut rows = Vec::with_capacity(size);
        for row in 0..size {
            rows.push(
                (0..size)
                    .map(|column| {
                        if row == column {
                            Number::ONE
                        } else {
                            Number::ZERO
                        }
                    })
                    .collect(),
            );
        }
        Ok(Extent::from_rows(rows))
    }

    /// The extent as syntax: a list, whose inner levels are quoted so that what
    /// comes out reads back in as what went in.
    ///
    /// This is SPEC property 3 for many quantities. A lone quantity crosses out
    /// as its figures; an extent crosses out as the list it is, which is a value
    /// the rest of the language already carries — `,` spreads it, a parameter
    /// list destructures it, `[count]` counts it, and a name bound to it reads
    /// back here as the same extent.
    #[must_use]
    pub fn to_expr(&self) -> Expr {
        match self {
            Extent::One(value) => Expr::Symbol(value.to_string()),
            Extent::Many(items) => Expr::Compose(
                items
                    .iter()
                    .map(|item| match item {
                        Extent::One(value) => Expr::Symbol(value.to_string()),
                        many @ Extent::Many(_) => Expr::Quote(Box::new(many.to_expr())),
                    })
                    .collect(),
            ),
        }
    }
}

/// The inner product of two runs of quantities.
fn dot(left: &[Number], right: &[Number]) -> Result<Number, NumberError> {
    left.iter()
        .zip(right)
        .try_fold(Number::ZERO, |total, (left, right)| {
            total.add(left.multiply(*right)?)
        })
}

/// Gauss-Jordan over the first `width` columns, carrying everything after them
/// along for the ride.
///
/// Answers the reduced rows and which columns held a pivot. One routine serves
/// the rank, the solve and the inverse, because they differ only in what they
/// ask of the pivots afterwards.
fn reduce(
    mut rows: Vec<Vec<Number>>,
    width: usize,
) -> Result<(Vec<Vec<Number>>, Vec<usize>), NumberError> {
    let height = rows.len();
    let mut pivots = Vec::new();
    let mut at = 0;
    for column in 0..width {
        if at == height {
            break;
        }
        let Some(found) = (at..height).find(|row| rows[*row][column] != Number::ZERO) else {
            continue;
        };
        rows.swap(found, at);
        let inverse = rows[at][column].reciprocal()?;
        for cell in &mut rows[at] {
            *cell = cell.multiply(inverse)?;
        }
        for row in 0..height {
            if row == at || rows[row][column] == Number::ZERO {
                continue;
            }
            let factor = rows[row][column];
            let (target, pivot) = if row < at {
                let (head, tail) = rows.split_at_mut(at);
                (&mut head[row], &tail[0])
            } else {
                let (head, tail) = rows.split_at_mut(row);
                (&mut tail[0], &head[at])
            };
            for (cell, pivot_cell) in target.iter_mut().zip(pivot) {
                *cell = cell.add(factor.multiply(*pivot_cell)?.negated())?;
            }
        }
        pivots.push(column);
        at += 1;
    }
    Ok((rows, pivots))
}

/// A shape in words, for a diagnostic: `3` for a vector, `2 by 3` for a matrix.
fn shape_text(shape: &[usize]) -> String {
    match shape {
        [] => "a lone quantity".to_string(),
        [only] => format!("a vector of {only}"),
        [rows, columns] => format!("a {rows} by {columns} matrix"),
        deeper => format!(
            "an extent of {}",
            deeper
                .iter()
                .map(usize::to_string)
                .collect::<Vec<_>>()
                .join(" by ")
        ),
    }
}

/// The same, for an extent that may not have a shape at all.
fn shape_of(extent: &Extent) -> String {
    extent.shape().map_or_else(
        |_| "a ragged extent".to_string(),
        |shape| shape_text(&shape),
    )
}

impl fmt::Display for Extent {
    /// Through the one formatter the mandala, the record and every other value
    /// already use, so an extent shows the same text wherever it is read.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&crate::syntax::format(&self.to_expr()))
    }
}
