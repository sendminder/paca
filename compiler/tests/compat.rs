use paca::check;

const OLD: &str = include_str!("../../examples/catalog.paca");

#[test]
fn detects_changes_to_existing_messages_and_both_protocols() {
    let old = check(OLD.as_bytes()).unwrap();
    let renamed = OLD
        .replace("message Item {", "message Product {")
        .replace("-> Item fails", "-> Product fails")
        .replace("return Item(", "return Product(");
    let err = check(renamed.as_bytes())
        .unwrap()
        .compatible_with(&old)
        .unwrap_err();
    assert_eq!(err.code, "E0601");
    for (code, before, after) in [
        ("E0601", "package catalog.v1", "package catalog.v2"),
        ("E0602", "name: string tag 2", "name: string tag 3"),
        (
            "E0602",
            "name: string tag 2",
            "name: string tag 2\n    active: bool tag 3",
        ),
        ("E0603", "/v1/items/", "/v1/products/"),
        ("E0603", "grpc GetItem", "grpc GetProduct"),
        ("E0604", "http 404", "http 410"),
        ("E0604", "grpc NOT_FOUND", "grpc UNAVAILABLE"),
    ] {
        let mut changed = OLD.replace(before, after);
        if after.ends_with("active: bool tag 3") {
            changed = changed.replace("name: \"pen\")", "name: \"pen\", active: true)");
        }
        let current = check(changed.as_bytes()).unwrap();
        let err = current.compatible_with(&old).unwrap_err();
        assert_eq!(err.code, code, "{before} -> {after}: {err:?}");
        assert!(changed.get(err.span.start..err.span.end).is_some());
    }
}

#[test]
fn does_not_depend_on_handler_names_order_or_source_formatting() {
    let old = check(OLD.as_bytes()).unwrap();
    for changed in [
        OLD.replace("getItem", "findItem"),
        OLD.replace(
            "id: i32 tag 1\n    name: string tag 2",
            "name: string tag 2\n    id: i32 tag 1",
        ),
        OLD.replace(
            "grpc GetItem calls",
            "grpc FindItem calls getItem\n    grpc GetItem calls",
        ),
        OLD.replace("name: \"pen\"", "name: \"pencil\""),
        OLD.replace('\n', "\r\n"),
    ] {
        let current = check(changed.as_bytes()).unwrap();
        current.compatible_with(&old).unwrap();
        let document = current.schema(paca::Schema::OpenApi).unwrap();
        assert!(document.contains(r#""operationId": "get_v1_items__id""#));
    }
}

#[test]
fn distinguishes_proto_additions_from_tag_and_type_changes() {
    let old = check(b"message Item { id: i32 tag 1\nname: string tag 2 }").unwrap();
    check(b"message Item { id: i32 tag 1\nname: string tag 2\nactive: bool tag 3 }")
        .unwrap()
        .compatible_with(&old)
        .unwrap();
    for text in [
        "id: i32 tag 1",
        "id: i32 tag 1\ntitle: string tag 2",
        "id: i64 tag 1\nname: string tag 2",
        "id: i32 tag 2\nname: string tag 1",
    ] {
        let program = check(format!("message Item {{ {text} }}").as_bytes()).unwrap();
        assert_eq!(program.compatible_with(&old).unwrap_err().code, "E0602");
    }
}
