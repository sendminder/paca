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
