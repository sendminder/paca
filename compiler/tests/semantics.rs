use paca::check;

fn reject(code: &str, source: &str) {
    let err = check(source.as_bytes()).unwrap_err();
    assert_eq!(err.code, code, "{source}\n{err:?}");
    assert!(source.get(err.span.start..err.span.end).is_some());
}

#[test]
fn names_signatures_scopes_and_control_flow() {
    check(include_bytes!("../../examples/decision.paca")).unwrap();
    let lib =
        check(b"func choose(ok: bool) -> i32 { if (ok) { return 1 } else { return 2 } }").unwrap();
    assert_eq!(lib.require_entry().unwrap_err().code, "E0205");
    for (code, source) in [
        ("E0203", "func print() { print(\"x\") }"),
        ("E0203", "func f(a: i32,a: i32) { print(\"a\") }"),
        ("E0203", "func f(a: i32) { if (true) { let a = 1 } }"),
        (
            "E0203",
            "func f() { print(\"a\") }\nfunc f() { print(\"b\") }",
        ),
        ("E0204", "func main() { unknown() }"),
        (
            "E0204",
            "func f() { if (true) { let name = \"local\" }\nprint(name) }",
        ),
        ("E0205", "func main(a: bool) { print(\"x\") }"),
        ("E0205", "func main() { main() }"),
        ("E0205", "func f() { g() }\nfunc g(n: i32) { print(\"g\") }"),
        ("E0206", "func f(x: bool) -> bool { if (x) { return x } }"),
        ("E0206", "func main() { return 1 }"),
        ("E0206", "func f() -> bool { return true\nreturn false }"),
        ("E0207", "func f() { let a = 1\na = 2 }"),
        ("E0207", "func f(n: i32) { n = 42 }"),
    ] {
        reject(code, source);
    }
}

#[test]
fn checking_never_coerces_variables_or_discards_return_values() {
    check(b"func test(n: i32) -> bool { return 0 <= n and n <= 2147483647 }").unwrap();
    check(b"func test() -> i64 { return 9223372036854775807 }").unwrap();
    for source in [
        "func f() { let n: i32 = true }",
        "func f(n: i32) -> i64 { return n }",
        "func f(n: i32) -> bool { let wide = 1\nreturn n == wide }",
        "func f(n: i32) { if (n) { print(\"x\") } }",
        "func f() { let x = print(\"x\") }",
        "func f() { let x = true and 1 }",
        "func f() { let x = \"a\" > \"b\" }",
        "func f() { let x = not 1 }",
        "func f() { var n = 1\nn = false }",
        "func f() -> bool { return true }\nfunc main() { f() }",
        "func f(n: i32) { print(\"ok\") }\nfunc main() { f(false) }",
    ] {
        reject("E0201", source);
    }
    reject("E0202", "func f() -> i32 { return 2147483648 }");
    reject("E0202", "func f(n: i32) -> bool { return 2147483648 < n }");
}

#[test]
fn ownership_tracks_both_continuing_and_returning_paths() {
    let lib = "func take(s: string) -> string { return s }\n";
    for body in [
        "let y = x\nprint(x)",
        "print(take(x))\nprint(x)",
        "if (b) { let y = x }\nprint(x)",
        "if (b and take(x) == \"paca\") { print(x) }",
    ] {
        reject(
            "E0401",
            &format!("{lib}func f(x: string,b: bool) {{ {body} }}"),
        );
    }
    reject(
        "E0402",
        &format!("{lib}func f(x: string) -> bool {{ return x == take(x) }}"),
    );
    check(format!("{lib}func f(x: string,b: bool) -> string {{ if (b) {{ return take(x) }}\nprint(x)\nreturn x }}").as_bytes()).unwrap();
    check(b"func f() { var x = \"old\"\nlet y = x\nx = \"new\"\nprint(x) }").unwrap();
}

#[test]
fn records_and_enum_constructors_require_complete_named_fields() {
    let prefix = "record Item { id: i32\nname: string }\nenum State { On\nOff }\n";
    for (code, expr) in [
        ("E0201", "Item(id: \"bad\", name: \"pen\")"),
        ("E0208", "Item(id: 7)"),
        ("E0203", "Item(id: 7, id: 8)"),
        ("E0204", "Item(id: 7, title: \"pen\")"),
        ("E0204", "State.Unknown"),
        ("E0204", "Unknown.On"),
        ("E0204", "item.other"),
        ("E0204", "State(id: 1)"),
        ("E0204", "Item.Unknown"),
        ("E0208", "item.name.length"),
    ] {
        reject(
            code,
            &format!("{prefix}func test(item: Item) {{ let v = {expr} }}"),
        );
    }
    for (code, input) in [
        ("E0208", "record Node { next: Option<Node> }"),
        ("E0208", "record A { next: B }\nrecord B { prev: A }"),
        ("E0203", "record A { id: i32\nid: i32 }"),
        ("E0204", "record A { id: Missing }"),
        ("E0203", "record A { id: i32 }\nenum A { Id }"),
        ("E0203", "enum State { On\nOn }"),
        ("E0204", "func f(x: Unknown) { print(\"hi\") }"),
    ] {
        reject(code, input);
    }
    check(format!("{prefix}func f(item: Item) -> Item {{ print(item.name)\nreturn Item(name: \"pen\", id: item.id) }}").as_bytes()).unwrap();
    reject(
        "E0401",
        &format!("{prefix}func f(item: Item) -> Item {{ let name = item.name\nreturn item }}"),
    );
}

#[test]
fn checked_calls_cannot_drop_errors() {
    let order = include_str!("../../examples/order.paca");
    check(order.as_bytes()).unwrap();
    reject(
        "E0301",
        &order.replace("try checkQuantity", "checkQuantity"),
    );
    reject(
        "E0303",
        &order.replace("    OutOfStock", "    OutOfStock\n    SaleClosed"),
    );
    let prefix = "enum A { Bad }\nenum B { Bad }\nfunc fall() -> i32 fails A { fail A.Bad }\nfunc ok() -> i32 { return 1 }\n";
    for (code, body) in [
        ("E0301", "func f() { fall() }"),
        ("E0301", "func f() -> i32 fails A { return fall() }"),
        ("E0301", "func f() { let x = Some(fall()) }"),
        ("E0302", "func f() -> i32 { return try fall() }"),
        ("E0302", "func f() -> i32 fails B { return try fall() }"),
        ("E0302", "func f() -> i32 fails A { return try ok() }"),
        ("E0302", "func f() -> i32 fails A { fail B.Bad }"),
        ("E0302", "func f() -> i32 fails Unknown { return 1 }"),
        ("E0302", "func f() { fail A.Bad }"),
        (
            "E0303",
            "func f() { match (fall()) { case Ok(_) { print(\"ok\") } } }",
        ),
        (
            "E0304",
            "func f() { match (fall()) { case Err(B.Bad) { print(\"bad\") } } }",
        ),
    ] {
        reject(code, &format!("{prefix}{body}"));
    }
}

#[test]
fn match_checks_exhaustiveness_captures_and_move_paths() {
    check(include_bytes!("../../examples/checkout.paca")).unwrap();
    check(b"func f() -> bool { return Some(1) != None and None != Some(1) }").unwrap();
    let prefix = "enum Flag { On\nOff }\n";
    for (code, body) in [
        ("E0201", "func f() { let x = None }"),
        ("E0201", "func f() -> Option<i32> { return Some(true) }"),
        (
            "E0204",
            "func f(x: Option<string>) { match (x) { case Some(v) { print(v) }\ncase None { print(v) } } }",
        ),
        (
            "E0203",
            "func f(x: Option<i32>) { match (x) { case Some(x) { print(\"a\") } } }",
        ),
        (
            "E0303",
            "func f(x: Option<i32>) { match (x) { case None { print(\"a\") } } }",
        ),
        (
            "E0303",
            "func f(x: Flag) { match (x) { case Flag.On { print(\"a\") } } }",
        ),
        (
            "E0304",
            "func f(x: Flag) { match (x) { case Flag.On { print(\"a\") }\ncase Flag.On { print(\"b\") } } }",
        ),
        (
            "E0304",
            "func f(x: Flag) { match (x) { case None { print(\"a\") } } }",
        ),
        (
            "E0401",
            "func f(x: Flag,a: string) { match (x) { case Flag.On { let y = a }\ncase Flag.Off { print(a) } }\nprint(a) }",
        ),
    ] {
        reject(code, &format!("{prefix}{body}"));
    }
    check(format!("{prefix}func f(x: Flag,a: string) -> string {{ match (x) {{ case Flag.On {{ return a }}\ncase Flag.Off {{ print(a) }} }}\nreturn a }}").as_bytes()).unwrap();
}
