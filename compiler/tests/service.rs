use paca::{Schema, check};

const CATALOG: &str = include_str!("../../examples/catalog.paca");

fn reject(code: &str, source: &str) {
    let err = check(source.as_bytes()).unwrap_err();
    assert_eq!(err.code, code, "{source}\n{err:?}");
    assert!(
        source
            .get(err.span.start..err.span.end)
            .is_some_and(|s| !s.is_empty())
    );
}

#[test]
fn proto_matches_the_service_documentation() {
    let program = check(CATALOG.as_bytes()).unwrap();
    let expected = include_str!("../../docs/DEVELOPMENT_PLAN.md")
        .split_once("```proto\n")
        .unwrap()
        .1
        .split_once("```")
        .unwrap()
        .0;
    assert_eq!(program.schema(Schema::Proto).unwrap(), expected);
    let service = &program.contract().services[0];
    assert_eq!(service.methods[0].handler, service.methods[1].handler);
    assert_eq!(service.methods[0].input, "GetItemRequest");
    assert_eq!(service.methods[0].output, "Item");
    let codes = service
        .errors_for(&service.methods[0])
        .map(|e| (e.http, e.grpc.as_deref()))
        .collect::<Vec<_>>();
    assert_eq!(
        codes,
        [
            (Some(400), Some("INVALID_ARGUMENT")),
            (Some(404), Some("NOT_FOUND"))
        ]
    );
}

#[test]
fn invalid_tags_and_unsupported_wire_types_fail_before_generation() {
    for tag in ["0", "19000", "19999", "536870912", "18446744073709551616"] {
        reject("E0501", &format!("message A {{ value: i32 tag {tag} }}"));
    }
    reject("E0501", "message A { id: i32 tag 01\nname: string tag 1 }");
    reject("E0501", "message A { value: Option<bool> tag 1 }");
    let program=check(b"message A { a: bool tag 0008\nb: bytes tag 18999\nc: i64 tag 20000\nd: i32 tag 536870911 }").unwrap();
    let schema = program.schema(Schema::Proto).unwrap();
    for part in [
        "bool a = 8;",
        "bytes b = 18999;",
        "int64 c = 20000;",
        "int32 d = 536870911;",
    ] {
        assert!(schema.contains(part));
    }
}

#[test]
fn checks_handler_signatures_route_uniqueness_and_status_coverage() {
    for (code, from, to) in [
        ("E0502", "calls getItem", "calls missing"),
        (
            "E0502",
            "message Item {\n    id: i32 tag 1\n    name: string tag 2",
            "record Item {\n    id: i32\n    name: string",
        ),
        (
            "E0502",
            "request: GetItemRequest",
            "request: GetItemRequest, again: i32",
        ),
        ("E0503", "/v1/items/{id}", "/v1/items/{other}"),
        ("E0503", "/v1/items/{id}", "/v1/items/{id}/{id}"),
        ("E0503", "/v1/items/{id}", "/v1/items/"),
        ("E0503", "/v1/items/{id}", "items/{id}"),
        ("E0503", "/v1/items/{id}", "/v1/{id}/.."),
        ("E0503", "/v1/items/{id}", "/v1/{id}?x=1"),
        ("E0503", "/v1/items/{id}", "/v1/items"),
        (
            "E0503",
            "grpc GetItem calls",
            "http GET \"/v1/items/{id}\" calls getItem\ngrpc GetItem calls",
        ),
        (
            "E0503",
            "grpc GetItem calls",
            "grpc GetItem calls getItem\ngrpc GetItem calls",
        ),
        ("E0504", "on ItemError.Missing http 404 grpc NOT_FOUND", ""),
        ("E0504", "on ItemError.Missing", "on ItemError.InvalidId"),
        ("E0504", "grpc NOT_FOUND", "grpc UNKNOWN_CODE"),
        ("E0504", "grpc NOT_FOUND", "grpc OK"),
        ("E0504", "grpc NOT_FOUND", ""),
        ("E0504", "http 404", "http 200"),
        ("E0504", "http 404", "http 600"),
    ] {
        assert!(CATALOG.contains(from));
        reject(code, &CATALOG.replace(from, to));
    }
}

#[test]
fn protocol_requirements_follow_each_handlers_actual_exposure() {
    let rest = CATALOG
        .replace("grpc GetItem calls getItem", "")
        .replace(" grpc INVALID_ARGUMENT", "")
        .replace(" grpc NOT_FOUND", "");
    let schema = check(rest.as_bytes())
        .unwrap()
        .schema(Schema::Proto)
        .unwrap();
    assert!(!schema.contains("service Catalog"));
    let post = rest.replace("GET \"/v1/items/{id}\"", "POST \"/v1/items\"");
    check(post.as_bytes()).unwrap();
    let grpc = CATALOG
        .replace("http GET \"/v1/items/{id}\" calls getItem", "")
        .replace(" http 400", "")
        .replace(" http 404", "");
    check(grpc.as_bytes()).unwrap();
    let two_services = format!(
        "{grpc}\nservice Other {{ grpc GetItem calls getItem\non ItemError.InvalidId grpc INVALID_ARGUMENT\non ItemError.Missing grpc NOT_FOUND }}"
    );
    check(two_services.as_bytes()).unwrap();
}

#[test]
fn openapi_distinguishes_post_bodies_path_parameters_and_wire_types() {
    let schema = check(
        br#"message Request {
    id: i64 tag 1
    payload: bytes tag 2
    active: bool tag 3
}
enum Error { Bad
Invalid }
service Api {
    http POST "/items" calls addItem
    on Error.Bad http 400
    on Error.Invalid http 400
}
func addItem(input: Request) -> Request fails Error { return input }"#,
    )
    .unwrap()
    .schema(Schema::OpenApi)
    .unwrap();
    for attribute in [
        "requestBody",
        "contentEncoding",
        "base64",
        "boolean",
        "pattern",
        "application/problem+json",
        "Bad",
        "Invalid",
    ] {
        assert!(schema.contains(attribute), "{attribute}");
    }
    assert!(!schema.contains("parameters"));
    assert_eq!(schema.matches(r#""400":"#).count(), 1);
    let grpc = CATALOG
        .replace("http GET \"/v1/items/{id}\" calls getItem", "")
        .replace(" http 400", "")
        .replace(" http 404", "");
    assert_eq!(
        check(grpc.as_bytes())
            .unwrap()
            .schema(Schema::OpenApi)
            .unwrap_err()
            .code,
        "E0505"
    );
    let hello = check(include_bytes!("../../examples/hello.paca")).unwrap();
    assert_eq!(hello.schema(Schema::Proto).unwrap_err().code, "E0505");
}

#[test]
fn service_paths_are_bounded_even_with_indirect_calls() {
    let echo = include_str!("../../examples/echo.paca");
    reject("E0403", &echo.replace("return input", "return echo(input)"));
    let indirect = echo.replace("return input", "return relay(input)")
        + "\nfunc relay(value: Payload) -> Payload { return echo(value) }\n";
    reject("E0403", &indirect);
    let independent = format!("{echo}\nfunc internal() -> bool {{ return internal() }}");
    check(independent.as_bytes()).unwrap();

    fn calls(depth: usize, twice: bool) -> String {
        let mut source =
            include_str!("../../examples/echo.paca").replace("return input", "return step0(input)");
        for i in 0..depth {
            let next = format!("step{}", i + 1);
            let call = if twice {
                format!("{next}({next}(item))")
            } else {
                format!("{next}(item)")
            };
            source.push_str(&format!(
                "\nfunc step{i}(item: Payload) -> Payload {{ return {call} }}\n"
            ));
        }
        source.push_str(&format!(
            "\nfunc step{depth}(item: Payload) -> Payload {{ return item }}\n"
        ));
        source
    }
    check(calls(12, true).as_bytes()).unwrap();
    reject("E0102", &calls(24, true));
    reject("E0102", &calls(1000, false));
}
