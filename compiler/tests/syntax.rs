use paca::{ast::Mapping, parse};

#[test]
fn parses_the_reference_programs_and_retains_service_contracts() {
    for example in ["hello", "checkout", "order", "catalog"] {
        let path = format!("{}/../examples/{example}.paca", env!("CARGO_MANIFEST_DIR"));
        let input = std::fs::read(path).unwrap();
        parse(&input).unwrap();
    }
    let input = include_bytes!("../../examples/catalog.paca");
    let catalog = parse(input).unwrap();
    assert_eq!(catalog.package.as_deref(), Some("catalog.v1"));
    assert_eq!(catalog.records[1].fields[1].tag.as_ref().unwrap().text, "2");
    let Mapping::Http { path, handler, .. } = &catalog.services[0].mappings[0] else {
        panic!("missing HTTP mapping")
    };
    assert_eq!(path.text, "/v1/items/{id}");
    assert_eq!(&input[handler.span.start..handler.span.end], b"getItem");
}

#[test]
fn respects_grouping_and_statement_boundaries() {
    for text in [
        "func f() { if true { print(1) } }",
        "func f() { return x and y or z }",
        "func f() { return a < b < c }",
        "func f() { match (a) { case Ok(v) { print(v) }\ncase None { print(0) } } }",
        "func f() { print(1,) }",
        "func f() { let some_name = 1 }",
        "func f() { let and = 1 }",
        "func f() { print(1) print(2) }",
        "func f() { if (true) { print(1) }\nelse { print(0) } }",
        "service Item { http PUT \"/items\" calls add }",
    ] {
        assert_eq!(parse(text.as_bytes()).unwrap_err().code, "E0101", "{text}");
    }
    let input = "// 1️⃣\r\nfunc f() { return x and (\r\ny or z\r\n) }";
    parse(input.as_bytes()).unwrap();
}

#[test]
fn nesting_is_bounded() {
    for (prefix, suffix, center) in [("(", ")", "true"), ("Some(", ")", "0"), ("f(", ")", "0")] {
        let input = format!(
            "func f() {{ return {}{center}{} }}",
            prefix.repeat(2000),
            suffix.repeat(2000)
        );
        assert_eq!(parse(input.as_bytes()).unwrap_err().code, "E0102");
    }
    let input = format!("func f() {{ return x{} }}", ".x".repeat(2000));
    assert_eq!(parse(input.as_bytes()).unwrap_err().code, "E0102");
}

#[test]
fn combined_nesting_is_checked_before_recursive_analysis() {
    let mut expr = "n".to_string();
    for _ in 0..36 {
        expr = format!("walk({expr}){}", ".a".repeat(40));
    }
    let input = format!("func walk(n: i32) -> i32 {{ return {expr} }}");
    parse(input.as_bytes()).unwrap();
    let err = paca::check(input.as_bytes()).unwrap_err();
    assert!(matches!(err.code, "E0102" | "E0208"));
    let input = format!("func {}() {{ print(\"x\") }}", "f".repeat(129));
    assert_eq!(parse(input.as_bytes()).unwrap_err().code, "E0102");
    let input = format!(
        "package a{}\nfunc f() {{ print(\"x\") }}",
        ".abc".repeat(70)
    );
    assert_eq!(parse(input.as_bytes()).unwrap_err().code, "E0102");
}

#[test]
fn arbitrary_bytes_and_truncated_services_return_bounded_diagnostics() {
    fn exercise(bytes: &[u8]) {
        if let Err(err) = paca::check(bytes) {
            assert!(
                err.span.start <= err.span.end && err.span.end <= bytes.len(),
                "{err:?}"
            );
            let rendered = err.render("input.paca", bytes, true);
            assert_eq!(rendered.lines().count(), 1);
        }
    }
    let sample = include_bytes!("../../examples/catalog.paca");
    for i in 0..=sample.len() {
        exercise(&sample[..i]);
    }
    // Fixed seeds keep every failure reproducible on both target platforms.
    let mut state = 0x4589_f6a1u32;
    let mut next = || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (state >> 24) as u8
    };
    for i in 0..1024 {
        let mut mutated = sample.to_vec();
        let index = i % mutated.len();
        mutated[index] = next();
        exercise(&mutated);
        let bytes: Vec<u8> = (0..next()).map(|_| next()).collect();
        exercise(&bytes);
    }
}
