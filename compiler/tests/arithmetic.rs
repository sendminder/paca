use paca::{Entry, check, format_source, parse};

fn reject(code: &str, source: &str) {
    let err = check(source.as_bytes()).unwrap_err();
    assert_eq!(err.code, code, "{source}\n{err:?}");
    assert!(
        source.get(err.span.start..err.span.end).is_some(),
        "{err:?}"
    );
}

#[test]
fn only_integer_literals_may_have_a_sign() {
    for source in [
        "func f() { let n = --1 }",
        "func f(n: i32) { let opposite = -n }",
        "func f() { let n = -(1) }",
        "func f() { let n = 1 - 2 }",
        "message A { id: i32 tag -1 }",
    ] {
        assert_eq!(
            parse(source.as_bytes()).unwrap_err().code,
            "E0101",
            "{source}"
        );
    }
    let formatted = format_source(b"func f()->i32{return - 2147483648}").unwrap();
    assert_eq!(formatted, "func f() -> i32 {\n    return -2147483648\n}\n");
    assert_eq!(format_source(formatted.as_bytes()).unwrap(), formatted);
    check(formatted.as_bytes()).unwrap();
    let source = "func f() -> i64 { return -9223372036854775809 }";
    let err = check(source.as_bytes()).unwrap_err();
    assert_eq!(err.code, "E0202");
    assert_eq!(
        &source[err.span.start..err.span.end],
        "-9223372036854775809"
    );
}

#[test]
fn widths_flow_from_the_context_or_either_operand() {
    let program = check(
        br#"func inc(n: i32) -> Option<i32> { return checkedAdd(1, n) }
func f(n: i32) -> bool {
    let a = checkedSub(-2, n)
    let b = checkedMul(n, -2)
    let c: Option<i32> = checkedNeg(-2)
    let d = checkedSub(-9223372036854775808, 1)
    return a == b and checkedDiv(-12, 2) == Some(n) and c == Some(n) and d == None
}
func main() { print("ok") }"#,
    )
    .unwrap();
    let source = program.rust_source(Entry::Main).unwrap().source;
    assert!(source.contains("(-12i32).checked_div(2i32)"));
    assert!(source.contains("(-9223372036854775808i64).checked_sub(1i64)"));
    for body in [
        "let a: Option<i32> = checkedAdd(1, 2147483648)",
        "let a = checkedSub(-2147483649, n)",
        "let a = checkedNeg(9223372036854775808)",
    ] {
        reject("E0202", &format!("func f(n: i32) {{ {body} }}"));
    }
}

#[test]
fn integer_operations_cannot_discard_failure_or_widen_values() {
    for call in [
        "checkedAdd(n, m)",
        "checkedAdd(m, n)",
        "checkedSub(n, true)",
        "checkedMul(\"2\", n)",
        "checkedDiv(n, checkedNeg(1))",
        "checkedRem(false, 1)",
        "checkedNeg(Some(1))",
    ] {
        reject(
            "E0201",
            &format!("func f(n: i32, m: i64) {{ let a = {call} }}"),
        );
    }
    reject("E0201", "func f() { checkedDiv(1, 0) }");
    reject("E0201", "func f() -> i32 { return checkedAdd(1, 2) }");
    reject(
        "E0201",
        "func f(n: i64) -> Option<i32> { return checkedNeg(n) }",
    );
    reject("E0302", "func f() { let a = try checkedSub(1, 2) }");
    reject("E0405", "func f(n: i32) { let a = checkedAdd(&n, 1) }");
    for call in [
        "checkedNeg()",
        "checkedNeg(0, 1)",
        "checkedAdd(1)",
        "checkedDiv(1, 2, 3)",
    ] {
        reject("E0205", &format!("func f() {{ let a = {call} }}"));
    }
    for name in [
        "checkedAdd",
        "checkedSub",
        "checkedMul",
        "checkedDiv",
        "checkedRem",
        "checkedNeg",
    ] {
        reject("E0203", &format!("func {name}() {{ print(\"x\") }}"));
    }
}
