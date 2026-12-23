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
fn borrowing_is_spelled_at_both_ends_and_cannot_be_stored() {
    for input in [
        "func main() { let a = &x }",
        "func main(x: Option<&string>) { print(x) }",
        "func f(x: string) -> &string { return x }",
        "record Box { x: &string }",
        "message Box { x: &string tag 1 }",
        "func f() { read(&make()) }",
        "func f() { read(&var (name)) }",
        "func f() { read(&\"literal\") }",
    ] {
        assert_eq!(
            parse(input.as_bytes()).unwrap_err().code,
            "E0101",
            "{input}"
        );
    }
    for call in [
        "read(x)",
        "read(&var x)",
        "change(&x)",
        "change(x)",
        "take(&x)",
        "print(&x)",
    ] {
        reject(
            "E0405",
            &format!(
                "func read(a: &string) {{ print(a) }}\nfunc change(a: &var string) {{ a = \"new\" }}\nfunc take(a: string) {{ print(a) }}\nfunc f() {{ var x = \"old\"\n{call} }}"
            ),
        );
    }
}

#[test]
fn loans_are_scoped_to_a_call_and_keep_outer_readers_alive() {
    const LIB: &str = r#"func read(a: &string) -> bool { return a == "ok" }
func bothTrue(a: &string, ok: bool) -> bool { return ok and read(&a) }
func change(a: &var string) -> bool {
    a = "updated"
    return true
}
func combine(a: &string, b: bool, c: bool) -> bool { return b and c }
"#;
    let valid = format!(
        "{LIB}func f() -> bool {{ var x = \"ok\"\nlet ok = bothTrue(&x, read(&x))\nreturn ok and change(&var x) and x == \"updated\" }}"
    );
    check(valid.as_bytes()).unwrap();
    reject(
        "E0402",
        &format!(
            "{LIB}func f() -> bool {{ var x = \"ok\"\nreturn combine(&x,read(&x),change(&var x)) }}"
        ),
    );
    reject(
        "E0402",
        &format!("{LIB}func f() -> bool {{ var x = \"ok\"\nreturn bothTrue(&x,change(&var x)) }}"),
    );
}

#[test]
fn aliases_and_moves_conflict_for_the_entire_root() {
    let lib = r#"record Product {
    name: string
    category: string
}
func both(a: &string, b: &var string) { b = "new" }
func pair(a: &var string, b: &var string) { b = "new" }
func take(a: &string, b: string) { print(b) }
func replace(a: &var string) -> string { a = "x"
return "y" }
"#;
    for call in [
        "both(&item.name, &var item.name)",
        "both(&item.name, &var item.category)",
        "pair(&var item.name, &var item.category)",
        "take(&item.name, item.name)",
        "let result = item.name == replace(&var item.name)",
    ] {
        reject(
            "E0402",
            &format!(
                "{lib}func f() {{ var item = Product(name: \"a\", category: \"b\")\n{call} }}"
            ),
        );
    }
    for call in ["mutate(&var n, n)", "mutate(&var n, peek(&n))"] {
        reject(
            "E0402",
            &format!(
                "func mutate(a: &var i32, b: i32) {{ a = b }}\nfunc peek(a: &i32) -> i32 {{ return a }}\nfunc f() {{ var n: i32 = 1\n{call} }}"
            ),
        );
    }
}

#[test]
fn borrowed_data_cannot_escape_or_be_moved_indirectly() {
    for body in [
        "func f(x: &string) -> string { return x }",
        "func f(x: &var string) { let y = x }",
        "func f(x: &string) -> Option<string> { return Some(x) }",
        "record R { name: string }\nfunc f(x: &R) -> string { return x.name }",
        "record R { name: string }\nfunc f(x: &string) -> R { return R(name: x) }",
        "func take(x: string) { print(x) }\nfunc f(x: &string) { take(x) }",
        "func f(x: &Option<string>) { match (x) { case Some(s) { print(s) }\ncase None { print(\"-\") } } }",
    ] {
        reject("E0404", body);
    }
    reject("E0207", "func f(s: &string) { s = \"bad\" }");
    for param in ["x: string", "x: &string"] {
        reject(
            "E0405",
            &format!(
                "func update(x: &var string) {{ x = \"new\" }}\nfunc f({param}) {{ update(&var x) }}"
            ),
        );
    }
    reject(
        "E0405",
        "func update(x: &var string) { x = \"a\" }\nfunc f() { let x = \"b\"\nupdate(&var x) }",
    );
    reject(
        "E0401",
        "func read(x: &string) { print(x) }\nfunc f(x: string) { let old = x\nread(&x) }",
    );
    reject(
        "E0201",
        "func read(x: &i32) -> i32 { return x }\nfunc f(x: i64) -> i32 { return read(&x) }",
    );
}

#[test]
fn service_boundaries_stay_owned_and_helpers_take_loans() {
    let catalog = include_str!("../../examples/catalog.paca");
    for prefix in ["&", "&var "] {
        reject(
            "E0502",
            &catalog.replace(
                "request: GetItemRequest",
                &format!("request: {prefix}GetItemRequest"),
            ),
        );
    }
    let source = catalog.replace("request.id < 1", "invalid(&request)")
        + "\nfunc invalid(req: &GetItemRequest) -> bool { return req.id < 1 }\n";
    let code = check(source.as_bytes())
        .unwrap()
        .rust_source(Entry::Main)
        .unwrap();
    assert!(code.web && code.source.contains("f_invalid(&v_request)"));
}

#[test]
fn formatter_keeps_loan_markers_with_their_arguments() {
    let source = b"func set(s:& var string,t:&string){set(& var s,& t)}";
    let first = format_source(source).unwrap();
    assert_eq!(
        first,
        "func set(s: &var string, t: &string) {\n    set(&var s, &t)\n}\n"
    );
    assert_eq!(format_source(first.as_bytes()).unwrap(), first);
}
