use super::{list, Rc, RefCell, Value};
use steel::{
    parser::parser::{Parser, SourceId},
    SteelVal,
};

/// Read data with Steel's unlowered parser. No plugin code runs here.
pub fn read_all(source: &str) -> Result<Vec<Value>, String> {
    Parser::new_flat(source, SourceId::none())
        .map(|form| {
            let expr = form.map_err(|e| e.to_string())?;
            let datum = steel::parser::tryfrom_visitor::TryFromExprKindForSteelVal::try_from_expr_kind_quoted(expr).map_err(|e| e.to_string())?;
            from_steel(&datum)
        })
        .collect()
}

/// Convert host arguments directly, without interpolation into Scheme code.
pub(crate) fn to_steel(value: &Value) -> Result<SteelVal, String> {
    Ok(match value {
        Value::Nil => SteelVal::ListV(Vec::new().into()),
        Value::Bool(b) => SteelVal::BoolV(*b),
        Value::Int(i) => SteelVal::IntV((*i).try_into().map_err(|_| "integer out of range")?),
        Value::Str(s) => SteelVal::StringV(s.as_str().into()),
        Value::Sym(s) => SteelVal::SymbolV(s.as_str().into()),
        Value::Pair(_, _) => {
            let mut items = Vec::new();
            let mut tail = value;
            while let Value::Pair(a, b) = tail {
                items.push(to_steel(a)?);
                tail = b;
            }
            if matches!(tail, Value::Nil) {
                SteelVal::ListV(items.into())
            } else {
                let mut rest = to_steel(tail)?;
                for mut item in items.into_iter().rev() {
                    rest = steel::primitives::lists::cons(&mut item, &mut rest)
                        .map_err(|e| e.to_string())?;
                }
                rest
            }
        }
        Value::Vec(v) => {
            SteelVal::VectorV(v.borrow().iter().map(to_steel).collect::<Result<_, _>>()?)
        }
    })
}

/// Accept only data supported by Kaos records.
pub(crate) fn from_steel(value: &SteelVal) -> Result<Value, String> {
    Ok(match value {
        SteelVal::BoolV(b) => Value::Bool(*b),
        SteelVal::IntV(n) => Value::Int(*n as i64),
        SteelVal::StringV(s) => Value::Str(Rc::new(s.to_string())),
        SteelVal::SymbolV(s) => Value::Sym(Rc::new(s.to_string())),
        SteelVal::Pair(p) => Value::Pair(
            Rc::new(from_steel(p.car_ref())?),
            Rc::new(from_steel(p.cdr_ref())?),
        ),
        SteelVal::ListV(v) => list(v.iter().map(from_steel).collect::<Result<_, _>>()?),
        SteelVal::VectorV(v) => Value::Vec(Rc::new(RefCell::new(
            v.iter().map(from_steel).collect::<Result<_, _>>()?,
        ))),
        _ => return Err(
            "expected a Scheme boolean, integer, string, symbol, list, pair or immutable vector"
                .into(),
        ),
    })
}
