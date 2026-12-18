// SPDX-License-Identifier: AGPL-3.0-only
//! Public Scheme data and host API. Engine types stay inside the adapter.
mod adapter;
pub use adapter::read_all;
pub mod runtime;
pub use runtime::Runtime;
use std::{cell::RefCell, rc::Rc};
/// A Scheme datum or value.
#[derive(Clone, Debug)]
pub enum Value {
    /// The empty list.
    Nil,
    /// `#t` / `#f`.
    Bool(bool),
    /// A signed 64-bit integer; the engine's only number.
    Int(i64),
    /// A string.
    Str(Rc<String>),
    /// A symbol.
    Sym(Rc<String>),
    /// A cons cell.
    Pair(Rc<Value>, Rc<Value>),
    /// A mutable vector.
    Vec(Rc<RefCell<Vec<Value>>>),
}
fn list(items: Vec<Value>) -> Value {
    items.into_iter().rev().fold(Value::Nil, |acc, item| {
        Value::Pair(Rc::new(item), Rc::new(acc))
    })
}

// ---------------------------------------------------------------- printer

/// Render a value in written form.
pub fn write(value: &Value) -> String {
    let mut out = String::new();
    write_into(value, &mut out);
    out
}

fn write_into(value: &Value, out: &mut String) {
    match value {
        Value::Nil => out.push_str("()"),
        Value::Bool(true) => out.push_str("#t"),
        Value::Bool(false) => out.push_str("#f"),
        Value::Int(n) => out.push_str(&n.to_string()),
        Value::Str(s) => {
            out.push('"');
            for c in s.chars() {
                if c == '"' || c == '\\' {
                    out.push('\\');
                }
                out.push(c);
            }
            out.push('"');
        }
        Value::Sym(s) => out.push_str(s),
        Value::Pair(car, cdr) => {
            out.push('(');
            write_into(car, out);
            let mut rest = cdr.as_ref().clone();
            while let Value::Pair(c2, tail) = rest {
                out.push(' ');
                write_into(&c2, out);
                rest = tail.as_ref().clone();
            }
            if !matches!(rest, Value::Nil) {
                out.push_str(" . ");
                write_into(&rest, out);
            }
            out.push(')');
        }
        Value::Vec(v) => {
            out.push_str("#(");
            for (i, item) in v.borrow().iter().enumerate() {
                if i > 0 {
                    out.push(' ');
                }
                write_into(item, out);
            }
            out.push(')');
        }
    }
}

#[cfg(test)]
mod tests;
