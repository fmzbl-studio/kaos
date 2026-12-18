//! Quantity: what a value is in the numeric plane.
//!
//! **Integers and rationals, never floats.** A language whose whole pitch is
//! that a run can be audited should not put `0.30000000000000004` in a trace
//! and ask a reader to accept it. A third is a third here, and it stays one
//! however many times it is added to itself.
//!
//! Everything is kept normalized — reduced by the greatest common divisor, sign
//! carried by the numerator — so equality is structural and two quantities that
//! are the same number are the same value. That matters more than it sounds:
//! the trichotomy gate branches on sign, and a denominator that could be
//! negative would make the sign of a value depend on how it was written.
//!
//! Overflow is an error rather than a wrap. A budget that silently became
//! negative would be worse than a run that stopped and said so.
//!
//! **A quantity has two parts, because `^` has a square root.** `^` negates,
//! and negating twice is the original — a half turn of the plane. Ask what a
//! *quarter* turn is and there is no rational answer, so the plane grows one:
//! `i`, whose square is `^1`. A quantity is therefore a flat part and a turned
//! part, `2+3i`, and every operator above extends to it in the one way that
//! keeps its laws. Nothing about the real line changes — a quantity with no
//! turned part behaves exactly as it did, prints exactly as it did, and reads
//! back exactly as it did.
//!
//! What does *not* extend is order. There is no arrangement of the turned
//! quantities in which multiplication behaves, so [`Number`] deliberately has
//! no `Ord`: comparison is [`Number::compare`], which refuses a turned operand
//! rather than answering. The same goes for a regime, which needs a remainder,
//! and for a magnitude that would be irrational — both say so instead.

use std::cmp::Ordering;
use std::fmt;

/// An exact rational, always normalized: `gcd(|num|, den) == 1`, `den > 0`.
///
/// One part of a quantity rather than a quantity — a program never holds one of
/// these, it holds a [`Number`], which is two.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Ratio {
    num: i128,
    den: i128,
}

/// A quantity in the numeric plane: a flat part and a turned part, `flat +
/// turn·i`. Both exact, both normalized, so equality is structural here too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Number {
    flat: Ratio,
    turn: Ratio,
}

/// What went wrong, in words a program's diagnostic can carry.
pub type NumberError = String;

fn gcd(mut a: i128, mut b: i128) -> i128 {
    while b != 0 {
        let t = b;
        b = a % b;
        a = t;
    }
    a.abs()
}

/// The exact square root of a whole number, or nothing when there is not one.
///
/// Binary search rather than a float and a correction: `(1e19 as f64) as i128`
/// is not `1e19`, and a magnitude that was off by one would be worse than a
/// magnitude that was refused. The upper bound squares past `i128`, which is
/// why the multiplication is checked — an overflow simply means the guess was
/// too high, which is the same branch as a square that was too large.
fn whole_root(value: i128) -> Option<i128> {
    if value < 0 {
        return None;
    }
    if value < 2 {
        return Some(value);
    }
    let (mut low, mut high) = (1i128, 1i128 << 64);
    while low <= high {
        let mid = low + (high - low) / 2;
        match mid.checked_mul(mid) {
            Some(square) if square == value => return Some(mid),
            Some(square) if square < value => low = mid + 1,
            _ => high = mid - 1,
        }
    }
    None
}

/// Is `a/b` a closer approximation to `n/d` than `c/e` is?
///
/// Both candidates come from the same continued fraction, so their errors are
/// small; the products below stay well inside range for anything that got here.
/// If one somehow does not, the caller keeps the convergent, which is never a
/// bad answer.
fn nearer(
    target_num: i128,
    target_den: i128,
    one_num: i128,
    one_den: i128,
    two_num: i128,
    two_den: i128,
) -> bool {
    let gap = |num: i128, den: i128| {
        target_num.checked_mul(den).and_then(|left| {
            num.checked_mul(target_den)
                .map(|right| (left - right).abs())
        })
    };
    match (gap(one_num, one_den), gap(two_num, two_den)) {
        (Some(one), Some(two)) => match (one.checked_mul(two_den), two.checked_mul(one_den)) {
            (Some(left), Some(right)) => left < right,
            _ => false,
        },
        _ => false,
    }
}

impl Ratio {
    const ZERO: Ratio = Ratio { num: 0, den: 1 };
    const ONE: Ratio = Ratio { num: 1, den: 1 };

    const fn integer(value: i128) -> Ratio {
        Ratio { num: value, den: 1 }
    }

    fn new(num: i128, den: i128) -> Result<Ratio, NumberError> {
        if den == 0 {
            return Err("division by zero".to_string());
        }
        let sign = if den < 0 { -1 } else { 1 };
        let divisor = gcd(num, den).max(1);
        Ok(Ratio {
            num: sign * (num / divisor),
            den: (den / divisor).abs(),
        })
    }

    /// Read one part the way a program writes it: `42`, `-7`, `3/4`.
    fn parse(text: &str) -> Result<Ratio, NumberError> {
        let text = text.trim();
        if text.is_empty() {
            return Err("empty quantity".to_string());
        }
        let (num, den) = match text.split_once('/') {
            Some((n, d)) => (n.trim(), d.trim()),
            None => (text, "1"),
        };
        let num: i128 = num
            .parse()
            .map_err(|_| format!("{text:?} is not a quantity"))?;
        let den: i128 = den
            .parse()
            .map_err(|_| format!("{text:?} is not a quantity"))?;
        Ratio::new(num, den)
    }

    fn add(self, other: Ratio) -> Result<Ratio, NumberError> {
        let num = self
            .num
            .checked_mul(other.den)
            .and_then(|left| {
                other
                    .num
                    .checked_mul(self.den)
                    .and_then(|r| left.checked_add(r))
            })
            .ok_or_else(|| "quantity overflowed".to_string())?;
        let den = self
            .den
            .checked_mul(other.den)
            .ok_or_else(|| "quantity overflowed".to_string())?;
        Ratio::new(num, den)
    }

    fn multiply(self, other: Ratio) -> Result<Ratio, NumberError> {
        let num = self
            .num
            .checked_mul(other.num)
            .ok_or_else(|| "quantity overflowed".to_string())?;
        let den = self
            .den
            .checked_mul(other.den)
            .ok_or_else(|| "quantity overflowed".to_string())?;
        Ratio::new(num, den)
    }

    const fn negated(self) -> Ratio {
        Ratio {
            num: -self.num,
            den: self.den,
        }
    }

    fn reciprocal(self) -> Result<Ratio, NumberError> {
        if self.num == 0 {
            return Err("zero has no reciprocal".to_string());
        }
        Ratio::new(self.den, self.num)
    }

    const fn is_integer(self) -> bool {
        self.den == 1
    }

    const fn magnitude(self) -> Ratio {
        Ratio {
            num: self.num.abs(),
            den: self.den,
        }
    }

    /// The exact square root, or nothing when it is irrational.
    ///
    /// A normalized ratio is reduced, so `num` and `den` share no factor and
    /// the root is rational exactly when each of them is a perfect square.
    fn root(self) -> Option<Ratio> {
        let num = whole_root(self.num)?;
        let den = whole_root(self.den)?;
        Ratio::new(num, den).ok()
    }

    /// The nearest ratio whose denominator is at most `bound`.
    ///
    /// Truncates the continued-fraction expansion, which gives the *best*
    /// rational approximation for the size of denominator allowed rather than
    /// merely a close one.
    fn nearest(self, bound: i128) -> Result<Ratio, NumberError> {
        if self.den <= bound {
            return Ok(self);
        }
        // Convergents of the continued fraction, which are exactly the best
        // approximations there are. Walk them until the denominator would
        // exceed the bound, then take the best step *toward* the one that
        // overshot — the semiconvergent — and keep whichever of the two lands
        // nearer.
        let (whole, part) = (self.num.abs(), self.den);
        let (mut n, mut d) = (whole, part);
        let (mut near_num, mut near_den) = (1i128, 0i128);
        let (mut far_num, mut far_den) = (0i128, 1i128);
        while d != 0 {
            let step = n / d;
            let num = step * near_num + far_num;
            let den = step * near_den + far_den;
            if den > bound {
                // How far along this step we can go and still fit.
                let room = (bound - far_den) / near_den;
                let (part_num, part_den) = (room * near_num + far_num, room * near_den + far_den);
                if nearer(whole, part, part_num, part_den, near_num, near_den) {
                    (near_num, near_den) = (part_num, part_den);
                }
                break;
            }
            (far_num, far_den) = (near_num, near_den);
            (near_num, near_den) = (num, den);
            (n, d) = (d, n % d);
        }
        let approximation = Ratio::new(near_num, near_den.max(1))?;
        Ok(if self.num < 0 {
            approximation.negated()
        } else {
            approximation
        })
    }
}

impl Number {
    /// Zero — and the identity of the monoid `$` folds with, so the empty fold
    /// answers this.
    pub const ZERO: Number = Number {
        flat: Ratio::ZERO,
        turn: Ratio::ZERO,
    };
    /// One.
    pub const ONE: Number = Number {
        flat: Ratio::ONE,
        turn: Ratio::ZERO,
    };
    /// The quarter turn — the square root of `^`.
    pub const I: Number = Number {
        flat: Ratio::ZERO,
        turn: Ratio::ONE,
    };

    /// A whole number.
    #[must_use]
    pub const fn integer(value: i128) -> Number {
        Number {
            flat: Ratio::integer(value),
            turn: Ratio::ZERO,
        }
    }

    /// A ratio, reduced. `den` of zero is refused rather than saturated: a
    /// program that divided by nothing asked a question with no answer, and
    /// answering it anyway is how a wrong number reaches a report.
    /// # Errors
    ///
    /// When `den` is zero.
    pub fn ratio(num: i128, den: i128) -> Result<Number, NumberError> {
        Ok(Number {
            flat: Ratio::new(num, den)?,
            turn: Ratio::ZERO,
        })
    }

    /// `(num/den)·i` — a quantity with nothing but a turned part.
    /// # Errors
    ///
    /// When `den` is zero.
    pub fn turned(num: i128, den: i128) -> Result<Number, NumberError> {
        Ok(Number {
            flat: Ratio::ZERO,
            turn: Ratio::new(num, den)?,
        })
    }

    /// `flat + turn·i`, from two quantities that are themselves flat.
    ///
    /// Refuses a turned part that is itself turned rather than quietly
    /// multiplying it in: a caller that passed one meant something, and
    /// guessing which thing is how a wrong number reaches a report.
    /// # Errors
    ///
    /// When either side has a turned part of its own.
    pub fn joined(flat: Number, turn: Number) -> Result<Number, NumberError> {
        if !flat.is_flat() || !turn.is_flat() {
            return Err("the two parts of a quantity are themselves flat".to_string());
        }
        Ok(Number {
            flat: flat.flat,
            turn: turn.flat,
        })
    }

    /// Whether this quantity lies on the real line — no turned part.
    ///
    /// The precondition of everything the turn does not extend to: order, a
    /// regime, a whole part.
    #[must_use]
    pub const fn is_flat(&self) -> bool {
        self.turn.num == 0
    }

    /// Whether this is a whole number — flat, with a denominator of one.
    #[must_use]
    pub const fn is_integer(&self) -> bool {
        self.is_flat() && self.flat.is_integer()
    }

    /// The whole part of the flat component, truncated toward zero. Used where
    /// a count is wanted and a ratio is what arrived; a turned part is not a
    /// count and does not survive this.
    #[must_use]
    pub const fn truncated(&self) -> i128 {
        self.flat.num / self.flat.den
    }

    /// The flat part on its own — `[flat]`.
    #[must_use]
    pub const fn flat_part(&self) -> Number {
        Number {
            flat: self.flat,
            turn: Ratio::ZERO,
        }
    }

    /// How far it is turned, as a flat quantity — `[turned]`. The coefficient
    /// of `i`, not the part itself, so it composes with everything that reads a
    /// quantity.
    #[must_use]
    pub const fn turn_part(&self) -> Number {
        Number {
            flat: self.turn,
            turn: Ratio::ZERO,
        }
    }

    /// The reflection across the real line, `a-bi` — `[conjugate]`.
    ///
    /// An involution, like `^`, and the two are the same thing on a flat
    /// quantity only when it is zero.
    #[must_use]
    pub const fn conjugate(self) -> Number {
        Number {
            flat: self.flat,
            turn: self.turn.negated(),
        }
    }

    /// Read a quantity the way a program writes one: `42`, `-7`, `3/4`, `i`,
    /// `3i`, `2+3i`, `-1/2-3/4i`.
    ///
    /// This is also the rule that lets the planes compose — a numeral that
    /// crossed out into the text plane and back in reads as itself, so a value
    /// bound by `=` in one plane is usable as a quantity in the other. That
    /// round trip is why the two-part form is read here even though `+` is an
    /// operator in source: a binding stores what [`fmt::Display`] wrote, and
    /// what it wrote has to read back.
    /// # Errors
    ///
    /// When the text does not read as a quantity.
    pub fn parse(text: &str) -> Result<Number, NumberError> {
        let text = text.trim();
        if text.is_empty() {
            return Err("empty quantity".to_string());
        }
        let Some(body) = text.strip_suffix('i') else {
            return Ok(Number {
                flat: Ratio::parse(text)?,
                turn: Ratio::ZERO,
            });
        };
        // `+` and `-` join the parts, and the one that joins them is the last
        // one that is not the sign of a denominator: `1/-2i` is one part, and
        // `1/2-3i` is two.
        let joint = body
            .char_indices()
            .rev()
            .find(|&(at, character)| {
                at > 0 && (character == '+' || character == '-') && !body[..at].ends_with('/')
            })
            .map(|(at, _)| at);
        // A coefficient of one is written as the bare unit, so an empty
        // coefficient — or a lone sign — is that one.
        let coefficient = |text: &str| match text {
            "" | "+" => Ok(Ratio::ONE),
            "-" => Ok(Ratio::ONE.negated()),
            other => Ratio::parse(other),
        };
        match joint {
            Some(at) => Ok(Number {
                flat: Ratio::parse(&body[..at])?,
                turn: coefficient(&body[at..])?,
            }),
            None => Ok(Number {
                flat: Ratio::ZERO,
                turn: coefficient(body)?,
            }),
        }
    }

    /// Whether a bare word is written as a quantity.
    ///
    /// Used by the plane to tell a numeral from a name: inside `| |` a token
    /// that reads as a number IS one, and anything else is a name to look up.
    /// `i` reads as a number now, which is why a name bound to something is
    /// looked up before a numeral is read — a program's own `i` still wins.
    #[must_use]
    pub fn looks_numeric(text: &str) -> bool {
        Number::parse(text).is_ok()
    }

    /// `a + b` — the monoid operation of this plane, part by part.
    ///
    /// Not `std::ops::Add`: addition here can fail, and a trait that must
    /// return a `Number` would have to saturate or panic to say so.
    /// # Errors
    ///
    /// When the result would overflow.
    #[allow(clippy::should_implement_trait)]
    pub fn add(self, other: Number) -> Result<Number, NumberError> {
        Ok(Number {
            flat: self.flat.add(other.flat)?,
            turn: self.turn.add(other.turn)?,
        })
    }

    /// `a * b`. The one operation the turn genuinely changes: `i * i` is `^1`,
    /// so the parts cross over and one of the products comes back negated.
    /// # Errors
    ///
    /// When the result would overflow.
    pub fn multiply(self, other: Number) -> Result<Number, NumberError> {
        Ok(Number {
            flat: self
                .flat
                .multiply(other.flat)?
                .add(self.turn.multiply(other.turn)?.negated())?,
            turn: self
                .flat
                .multiply(other.turn)?
                .add(self.turn.multiply(other.flat)?)?,
        })
    }

    /// `-a` — the involution. Applying it twice is exactly the original, which
    /// is the same law `^` obeys in the text plane. A half turn, and both parts
    /// take it.
    #[must_use]
    pub const fn negated(self) -> Number {
        Number {
            flat: self.flat.negated(),
            turn: self.turn.negated(),
        }
    }

    /// `1/a`. Refused for zero, which has no reciprocal.
    ///
    /// The conjugate over the norm — which is how dividing by a turned
    /// quantity stays exact: the denominator becomes flat, and both parts are
    /// then an ordinary rational division.
    /// # Errors
    ///
    /// When the quantity is zero, or the norm overflows.
    pub fn reciprocal(self) -> Result<Number, NumberError> {
        if self == Number::ZERO {
            return Err("zero has no reciprocal".to_string());
        }
        let norm = self.norm_ratio()?;
        let scale = norm.reciprocal()?;
        Ok(Number {
            flat: self.flat.multiply(scale)?,
            turn: self.turn.negated().multiply(scale)?,
        })
    }

    /// `a mod n`, with the sign of `n` — the regime `/` establishes.
    ///
    /// Defined for whole numbers only. A remainder of a third has no reading
    /// anyone agrees on, and inventing one here would make a digital root
    /// depend on how a quantity happened to be written. A turned quantity is
    /// refused for the same reason twice over: it has no remainder, and it has
    /// no sign for one to carry.
    /// # Errors
    ///
    /// When either side is not a whole flat number, or the regime is zero.
    pub fn modulo(self, regime: Number) -> Result<Number, NumberError> {
        if !self.is_flat() || !regime.is_flat() {
            return Err("a regime interprets a flat quantity".to_string());
        }
        if !self.is_integer() || !regime.is_integer() {
            return Err("a regime applies to whole numbers".to_string());
        }
        if regime.flat.num == 0 {
            return Err("a regime of zero divides by nothing".to_string());
        }
        let rest = self.flat.num.rem_euclid(regime.flat.num.abs());
        Ok(Number::integer(if regime.flat.num < 0 && rest != 0 {
            rest - regime.flat.num.abs()
        } else {
            rest
        }))
    }

    /// The nearest quantity whose denominators are at most `limit`.
    ///
    /// Exactness has a cost that only shows up in iteration: Newton's method on
    /// nine returns `76293945313/25431315104` rather than `3`, and every round
    /// multiplies the denominator again. Without a way to step back onto a
    /// coarser grid, any iterative method here grows until it stops being
    /// readable — which is the same complaint about floats, arriving from the
    /// other direction.
    ///
    /// Both parts are moved onto the grid, because the same iteration that
    /// blows up a flat denominator blows up a turned one.
    ///
    /// # Errors
    ///
    /// When `limit` is not a whole flat number of at least one.
    pub fn nearest(self, limit: Number) -> Result<Number, NumberError> {
        if !limit.is_integer() || limit.flat.num < 1 {
            return Err("a bound on a denominator is a whole number of at least one".to_string());
        }
        let bound = limit.flat.num;
        Ok(Number {
            flat: self.flat.nearest(bound)?,
            turn: self.turn.nearest(bound)?,
        })
    }

    /// `a² + b²` — the norm, and the one measure of size a turned quantity
    /// always has exactly.
    /// # Errors
    ///
    /// When the result would overflow.
    pub fn norm(self) -> Result<Number, NumberError> {
        Ok(Number {
            flat: self.norm_ratio()?,
            turn: Ratio::ZERO,
        })
    }

    fn norm_ratio(self) -> Result<Ratio, NumberError> {
        self.flat
            .multiply(self.flat)?
            .add(self.turn.multiply(self.turn)?)
    }

    /// Magnitude — how far from zero, which on the real line is the quantity
    /// without its sign.
    ///
    /// Turned, it is the square root of the norm, and that root is usually
    /// irrational: `3+4i` is exactly `5`, `1+i` is exactly nothing this plane
    /// can hold. Refused rather than approximated, and the diagnostic names
    /// [`Number::norm`], which is always exact — the same rule as
    /// [`Number::nearest`], where the grid is asked for and never assumed.
    /// # Errors
    ///
    /// When the magnitude is irrational, or the norm overflows.
    pub fn magnitude(self) -> Result<Number, NumberError> {
        if self.is_flat() {
            return Ok(Number {
                flat: self.flat.magnitude(),
                turn: Ratio::ZERO,
            });
        }
        let norm = self.norm_ratio()?;
        match norm.root() {
            Some(root) => Ok(Number {
                flat: root,
                turn: Ratio::ZERO,
            }),
            None => Err(format!(
                "the magnitude of {self} is not exact — its norm is {norm}, \
                 whose square root is irrational; `[norm]` is the size that is"
            )),
        }
    }

    /// The exact square root, where this plane has one.
    ///
    /// A negative quantity does have one and it is turned — that is what the
    /// turn is for, and `2i` squares to `^4` exactly. What is refused is an
    /// irrational root, on the standing rule that nothing here is approximated
    /// at a precision nobody asked for, and the root of a quantity that is
    /// already turned: that one needs the root of its own magnitude first, so
    /// it is exact only by coincidence and the coincidence is not worth the
    /// arithmetic.
    /// # Errors
    ///
    /// When the quantity is turned, or when its root is irrational.
    pub fn root(self) -> Result<Number, NumberError> {
        if !self.is_flat() {
            return Err(format!(
                "{self} is turned, and this plane takes roots along the line only"
            ));
        }
        let negative = self.flat.num < 0;
        let size = self.flat.magnitude();
        let Some(root) = size.root() else {
            return Err(format!("the square root of {self} is irrational"));
        };
        Ok(if negative {
            Number {
                flat: Ratio::ZERO,
                turn: root,
            }
        } else {
            Number {
                flat: root,
                turn: Ratio::ZERO,
            }
        })
    }

    /// Negative, zero, or positive — what the trichotomy gate branches on.
    ///
    /// A turned quantity has no sign: it is not above or below zero, it is off
    /// to one side of it.
    /// # Errors
    ///
    /// When the quantity is turned.
    pub fn sign(self) -> Result<Ordering, NumberError> {
        if !self.is_flat() {
            return Err(format!("{self} is turned, so it has no sign"));
        }
        Ok(self.flat.num.cmp(&0))
    }

    /// Order, where there is one.
    ///
    /// Not `Ord`, and not `PartialOrd` either: there is no arrangement of the
    /// turned quantities that multiplication respects, so an `Ord` here would
    /// have to invent one — and a `PartialOrd` returning `None` would make `<`
    /// silently false for a pair that has no order, which is a wrong answer
    /// wearing the shape of a right one. A caller that wants order has to
    /// handle not having it.
    /// # Errors
    ///
    /// When either quantity is turned.
    pub fn compare(self, other: Number) -> Result<Ordering, NumberError> {
        if !self.is_flat() || !other.is_flat() {
            return Err(format!(
                "{self} and {other} have no order — only flat quantities lie on a line"
            ));
        }
        Ok(compare(
            self.flat.num,
            self.flat.den,
            other.flat.num,
            other.flat.den,
        ))
    }
}

/// Compare `a/b` against `c/d` exactly, without ever multiplying them.
///
/// Cross-multiplication is the obvious way and it overflows for values that
/// are themselves perfectly representable — two quantities near the limit
/// compare equal because their products saturate, which is a wrong answer
/// rather than a refused one.
///
/// This walks the continued-fraction expansion instead: compare whole parts,
/// and if they agree, compare the remainders — which means comparing their
/// reciprocals, so the order flips each round. Euclid guarantees it stops.
fn compare(mut a: i128, mut b: i128, mut c: i128, mut d: i128) -> Ordering {
    let mut flipped = false;
    loop {
        let (whole_left, whole_right) = (a.div_euclid(b), c.div_euclid(d));
        if whole_left != whole_right {
            let ordering = whole_left.cmp(&whole_right);
            return if flipped {
                ordering.reverse()
            } else {
                ordering
            };
        }
        let (rest_left, rest_right) = (a.rem_euclid(b), c.rem_euclid(d));
        match (rest_left == 0, rest_right == 0) {
            (true, true) => return Ordering::Equal,
            (true, false) => {
                return if flipped {
                    Ordering::Greater
                } else {
                    Ordering::Less
                }
            }
            (false, true) => {
                return if flipped {
                    Ordering::Less
                } else {
                    Ordering::Greater
                }
            }
            (false, false) => {}
        }
        // Comparing the remainders means comparing their reciprocals, which
        // reverses the order — hence the flag rather than a second branch.
        (a, b, c, d) = (b, rest_left, d, rest_right);
        flipped = !flipped;
    }
}

impl fmt::Display for Ratio {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.den == 1 {
            write!(formatter, "{}", self.num)
        } else {
            write!(formatter, "{}/{}", self.num, self.den)
        }
    }
}

impl fmt::Display for Number {
    /// The decimal form a quantity takes when it crosses into the text plane.
    ///
    /// A flat quantity writes exactly what it always wrote — the turn is
    /// invisible until there is one. A turned quantity writes `2+3i`, with the
    /// coefficient of one left off as mathematics leaves it off, and every form
    /// it can produce reads back through [`Number::parse`].
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.turn.num == 0 {
            return write!(formatter, "{}", self.flat);
        }
        let size = self.turn.magnitude();
        let unit = size == Ratio::ONE;
        if self.flat.num == 0 {
            let sign = if self.turn.num < 0 { "-" } else { "" };
            return if unit {
                write!(formatter, "{sign}i")
            } else {
                write!(formatter, "{}i", self.turn)
            };
        }
        let sign = if self.turn.num < 0 { '-' } else { '+' };
        if unit {
            write!(formatter, "{}{sign}i", self.flat)
        } else {
            write!(formatter, "{}{sign}{size}i", self.flat)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_third_added_three_times_is_exactly_one() {
        // The reason there are no floats. In binary this is 0.9999999999999999.
        let third = Number::ratio(1, 3).unwrap();
        let sum = third.add(third).unwrap().add(third).unwrap();
        assert_eq!(sum, Number::ONE);
        assert_eq!(sum.to_string(), "1");
    }

    #[test]
    fn quantities_are_normalized_so_equality_is_structural() {
        assert_eq!(Number::ratio(2, 4).unwrap(), Number::ratio(1, 2).unwrap());
        assert_eq!(Number::ratio(1, -2).unwrap().to_string(), "-1/2");
        assert_eq!(Number::ratio(-4, -8).unwrap().to_string(), "1/2");
        // And the turned part is normalized by the same rule.
        assert_eq!(Number::turned(2, 4).unwrap(), Number::turned(1, 2).unwrap());
        assert_eq!(Number::turned(1, -2).unwrap().to_string(), "-1/2i");
    }

    #[test]
    fn negation_is_an_involution() {
        // The same law `^` obeys in the text plane.
        for n in [
            Number::integer(7),
            Number::ratio(-3, 5).unwrap(),
            Number::ZERO,
            Number::I,
            Number::joined(Number::integer(2), Number::integer(-3)).unwrap(),
        ] {
            assert_eq!(n.negated().negated(), n);
        }
    }

    #[test]
    fn a_numeral_crossing_out_and_back_reads_as_itself() {
        // What lets the two planes compose: a value bound in one is usable in
        // the other. It has to hold for every form Display can write, or a
        // binding is where a quantity quietly stops being one.
        for n in [
            Number::integer(42),
            Number::integer(-7),
            Number::ratio(3, 4).unwrap(),
            Number::I,
            Number::I.negated(),
            Number::turned(3, 1).unwrap(),
            Number::turned(-3, 4).unwrap(),
            Number::joined(Number::integer(2), Number::integer(3)).unwrap(),
            Number::joined(Number::integer(2), Number::integer(-1)).unwrap(),
            Number::joined(Number::ratio(-1, 2).unwrap(), Number::ratio(-3, 4).unwrap()).unwrap(),
        ] {
            assert_eq!(Number::parse(&n.to_string()).unwrap(), n, "{n}");
        }
    }

    #[test]
    fn the_quarter_turn_squares_to_the_half_turn() {
        // The whole reason the turn exists: `^` is an involution, so it is a
        // half turn, and this is the thing whose square is that.
        assert_eq!(
            Number::I.multiply(Number::I).unwrap(),
            Number::ONE.negated()
        );
        // Which makes it a fourth root of one, so four of them come home.
        let mut turning = Number::ONE;
        for _ in 0..4 {
            turning = turning.multiply(Number::I).unwrap();
        }
        assert_eq!(turning, Number::ONE);
    }

    #[test]
    fn multiplication_crosses_the_parts_over() {
        // (2+3i)(4+5i) = 8+10i+12i-15 = -7+22i.
        let left = Number::joined(Number::integer(2), Number::integer(3)).unwrap();
        let right = Number::joined(Number::integer(4), Number::integer(5)).unwrap();
        assert_eq!(left.multiply(right).unwrap().to_string(), "-7+22i");
        // And it commutes, which is the law that fixed the sign above.
        assert_eq!(left.multiply(right).unwrap(), right.multiply(left).unwrap());
    }

    #[test]
    fn a_turned_quantity_divides_exactly() {
        // The reason the reciprocal goes through the conjugate: it keeps the
        // denominator flat, so nothing has to be approximated.
        let z = Number::joined(Number::integer(1), Number::integer(1)).unwrap();
        assert_eq!(z.reciprocal().unwrap().to_string(), "1/2-1/2i");
        assert_eq!(z.multiply(z.reciprocal().unwrap()).unwrap(), Number::ONE);
        assert_eq!(Number::I.reciprocal().unwrap(), Number::I.negated());
    }

    #[test]
    fn a_conjugate_is_an_involution_and_a_norm_is_flat() {
        let z = Number::joined(Number::integer(3), Number::integer(4)).unwrap();
        assert_eq!(z.conjugate().to_string(), "3-4i");
        assert_eq!(z.conjugate().conjugate(), z);
        // A quantity times its conjugate IS its norm — which is why the norm is
        // the size that never needs a root.
        assert_eq!(z.multiply(z.conjugate()).unwrap(), Number::integer(25));
        assert_eq!(z.norm().unwrap(), Number::integer(25));
        assert!(z.norm().unwrap().is_flat());
    }

    #[test]
    fn the_parts_come_apart_and_go_back_together() {
        let z = Number::joined(Number::integer(2), Number::ratio(-3, 4).unwrap()).unwrap();
        assert_eq!(z.flat_part(), Number::integer(2));
        assert_eq!(z.turn_part(), Number::ratio(-3, 4).unwrap());
        assert!(z.turn_part().is_flat(), "how far, not the part itself");
        assert_eq!(Number::joined(z.flat_part(), z.turn_part()).unwrap(), z);
        // A part that is itself turned is refused rather than folded in.
        assert!(Number::joined(Number::I, Number::ONE).is_err());
    }

    #[test]
    fn dividing_by_nothing_is_refused_rather_than_saturated() {
        assert!(Number::ratio(1, 0).is_err());
        assert!(Number::turned(1, 0).is_err());
        assert!(Number::ZERO.reciprocal().is_err());
    }

    #[test]
    fn a_regime_reduces_the_way_a_digital_root_needs() {
        let nine = Number::integer(9);
        assert_eq!(
            Number::integer(38).modulo(nine).unwrap(),
            Number::integer(2)
        );
        // Negative values still land inside the regime, which is what makes
        // reduction total rather than conditional on sign.
        assert_eq!(
            Number::integer(-1).modulo(nine).unwrap(),
            Number::integer(8)
        );
        // And a ratio has no agreed remainder, so it is refused.
        assert!(Number::ratio(1, 2).unwrap().modulo(nine).is_err());
        // Nor does a turned quantity, which has no sign for one to carry.
        assert!(Number::I.modulo(nine).is_err());
        assert!(Number::integer(38).modulo(Number::I).is_err());
    }

    #[test]
    fn overflow_stops_the_run_rather_than_wrapping() {
        let huge = Number::integer(i128::MAX);
        assert!(huge.add(huge).is_err());
        assert!(huge.multiply(huge).is_err());
        // Including in the parts a turn adds: a norm is two squares and a sum.
        let turned = Number::turned(i128::MAX, 1).unwrap();
        assert!(turned.norm().is_err());
        assert!(turned.magnitude().is_err());
    }

    #[test]
    fn ordering_survives_values_whose_product_would_not() {
        let big = Number::ratio(i128::MAX, 7).unwrap();
        let bigger = Number::ratio(i128::MAX, 3).unwrap();
        assert_eq!(big.compare(bigger).unwrap(), Ordering::Less);
        assert_eq!(big.compare(big).unwrap(), Ordering::Equal);
    }

    #[test]
    fn a_turned_quantity_has_no_order_and_no_sign() {
        // Refused rather than answered. There is no arrangement of these that
        // multiplication respects, and a `<` that quietly said no would be a
        // wrong answer in the shape of a right one.
        assert!(Number::I.compare(Number::ONE).is_err());
        assert!(Number::ONE.compare(Number::I).is_err());
        assert!(Number::I.sign().is_err());
        assert_eq!(Number::integer(-2).sign().unwrap(), Ordering::Less);
        // Equality is untouched: it is structural, and needs no line to sit on.
        assert_eq!(Number::I, Number::turned(1, 1).unwrap());
        assert_ne!(Number::I, Number::ONE);
    }

    #[test]
    fn a_magnitude_is_exact_or_it_is_refused() {
        // The Pythagorean pairs land exactly, and the plane says so.
        let three_four = Number::joined(Number::integer(3), Number::integer(4)).unwrap();
        assert_eq!(three_four.magnitude().unwrap(), Number::integer(5));
        // A rational one too, since a reduced ratio's root needs both halves.
        let ratio =
            Number::joined(Number::ratio(3, 5).unwrap(), Number::ratio(4, 5).unwrap()).unwrap();
        assert_eq!(ratio.magnitude().unwrap(), Number::ONE);
        // And the ordinary case is irrational, so it is a diagnostic that names
        // the size which is exact rather than a rounding nobody asked for.
        let error = Number::joined(Number::ONE, Number::ONE)
            .unwrap()
            .magnitude()
            .unwrap_err();
        assert!(error.contains("[norm]"), "{error}");
        assert_eq!(
            Number::joined(Number::ONE, Number::ONE)
                .unwrap()
                .norm()
                .unwrap(),
            Number::integer(2)
        );
    }

    /// The reason `nearest` exists: Newton's method on nine returns a value
    /// that IS three to eleven figures and is unreadable as one.
    #[test]
    fn an_iteration_that_blew_up_can_be_stepped_back_onto_a_coarse_grid() {
        let converged = Number::ratio(76_293_945_313, 25_431_315_104).unwrap();
        assert_eq!(
            converged.nearest(Number::integer(100)).unwrap(),
            Number::integer(3)
        );
        assert_eq!(
            converged.nearest(Number::integer(1)).unwrap(),
            Number::integer(3)
        );
        // Both parts land on the grid — an iteration over turned quantities
        // grows the turned denominator exactly as fast.
        let turned = Number::joined(converged, converged).unwrap();
        assert_eq!(
            turned.nearest(Number::integer(100)).unwrap(),
            Number::joined(Number::integer(3), Number::integer(3)).unwrap()
        );
    }

    #[test]
    fn a_coarser_grid_gives_the_best_approximation_on_it_not_merely_a_close_one() {
        // 22/7 is the best approximation to pi with a denominator under 15, and
        // 355/113 the best under 16604 — the classic pair. A truncation that
        // ignored semiconvergents would miss 311/99.
        let pi = Number::ratio(314_159_265_359, 100_000_000_000).unwrap();
        assert_eq!(
            pi.nearest(Number::integer(10)).unwrap(),
            Number::ratio(22, 7).unwrap()
        );
        assert_eq!(
            pi.nearest(Number::integer(99)).unwrap(),
            Number::ratio(311, 99).unwrap()
        );
        assert_eq!(
            pi.nearest(Number::integer(200)).unwrap(),
            Number::ratio(355, 113).unwrap()
        );
    }

    #[test]
    fn rounding_keeps_the_sign_and_leaves_what_already_fits_alone() {
        let third = Number::ratio(-1, 3).unwrap();
        assert_eq!(third.nearest(Number::integer(3)).unwrap(), third);
        assert_eq!(third.nearest(Number::integer(1)).unwrap(), Number::ZERO);
        assert_eq!(
            Number::ratio(-76_293_945_313, 25_431_315_104)
                .unwrap()
                .nearest(Number::integer(100))
                .unwrap(),
            Number::integer(-3)
        );
        assert!(Number::ONE.nearest(Number::ZERO).is_err());
        assert!(Number::ONE.nearest(Number::ratio(1, 2).unwrap()).is_err());
        // A grid is a flat count of denominators, not a turn.
        assert!(Number::ONE.nearest(Number::I).is_err());
    }

    #[test]
    fn magnitude_drops_the_sign_and_nothing_else() {
        let value = Number::ratio(-3, 4).unwrap();
        assert_eq!(value.magnitude().unwrap(), Number::ratio(3, 4).unwrap());
        assert_eq!(
            value.magnitude().unwrap().magnitude().unwrap(),
            value.magnitude().unwrap()
        );
        assert_eq!(Number::ZERO.magnitude().unwrap(), Number::ZERO);
    }

    #[test]
    fn what_reads_as_a_quantity_and_what_does_not() {
        assert!(Number::looks_numeric("42"));
        assert!(Number::looks_numeric("-7"));
        assert!(Number::looks_numeric("3/4"));
        assert!(Number::looks_numeric("i"));
        assert!(Number::looks_numeric("3i"));
        assert!(Number::looks_numeric("2+3i"));
        assert!(Number::looks_numeric("-1/2-3/4i"));
        assert!(!Number::looks_numeric("calls"));
        assert!(!Number::looks_numeric("std-twice"));
        assert!(!Number::looks_numeric(""));
        // A word that merely ENDS in the unit is a word. This is the whole
        // reason the coefficient is parsed rather than assumed: `pi` and `ii`
        // are names, and a plane that read them as quantities would swallow
        // half the library's identifiers.
        assert!(!Number::looks_numeric("pi"));
        assert!(!Number::looks_numeric("ii"));
        assert!(!Number::looks_numeric("i2"));
        assert!(!Number::looks_numeric("std-i"));
    }

    #[test]
    fn the_form_that_joins_the_parts_is_the_last_sign_that_is_not_a_denominators() {
        // `1/-2i` is one part written awkwardly; `1/2-3i` is two parts. The
        // difference is whether the sign follows a solidus, and getting it
        // wrong would break the round trip for exactly the values that need it.
        assert_eq!(
            Number::parse("1/-2i").unwrap(),
            Number::turned(-1, 2).unwrap()
        );
        assert_eq!(
            Number::parse("1/2-3i").unwrap(),
            Number::joined(Number::ratio(1, 2).unwrap(), Number::integer(-3)).unwrap()
        );
        assert_eq!(
            Number::parse("2+i").unwrap(),
            Number::joined(Number::integer(2), Number::ONE).unwrap()
        );
        assert_eq!(Number::parse("-i").unwrap(), Number::I.negated());
        // A turned part that cancels leaves an ordinary flat quantity, printed
        // as one — so `$` of a quantity and its conjugate is just a number.
        let z = Number::joined(Number::integer(2), Number::integer(3)).unwrap();
        assert_eq!(z.add(z.conjugate()).unwrap().to_string(), "4");
    }
}
