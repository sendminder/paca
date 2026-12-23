//! Closed set of built-ins. Never use an input identifier as a Rust method.
pub(crate) struct Operation {
    pub(crate) method: &'static str,
    pub(crate) arity: usize,
}

pub(crate) fn operation(name: &str) -> Option<Operation> {
    let (method, arity) = match name {
        "checkedAdd" => ("checked_add", 2),
        "checkedSub" => ("checked_sub", 2),
        "checkedMul" => ("checked_mul", 2),
        "checkedDiv" => ("checked_div", 2),
        "checkedRem" => ("checked_rem", 2),
        "checkedNeg" => ("checked_neg", 1),
        _ => return None,
    };
    Some(Operation { method, arity })
}
