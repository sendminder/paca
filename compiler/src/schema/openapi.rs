use super::json::{
    Json::{self, Array, Bool, Number, Object},
    Map, obj, text,
};
use crate::{
    Program,
    ast::Type,
    contract::{Field, Message, Method, Service, Transport},
    diagnostic::{Diagnostic, Result, Span},
};
use std::{collections::BTreeMap, fmt::Write};

fn field_schema(field: &Field) -> Json {
    match field.ty {
        Type::I32 => obj([
            ("type", text("integer")),
            ("format", text("int32")),
            ("minimum", Number(i32::MIN as i64)),
            ("maximum", Number(i32::MAX as i64)),
        ]),
        Type::I64 => obj([
            ("type", text("string")),
            ("pattern", text("^(0|-?[1-9][0-9]*)$")),
            ("description", text("Signed 64-bit decimal integer")),
        ]),
        Type::Text => obj([("type", text("string"))]),
        Type::Bytes => obj([
            ("type", text("string")),
            ("contentEncoding", text("base64")),
        ]),
        Type::Bool => obj([("type", text("boolean"))]),
        _ => unreachable!("non-wire type in checked contract"),
    }
}

fn definition(message: &Message) -> Json {
    let properties = message
        .fields
        .iter()
        .map(|f| (f.name.clone(), field_schema(f)))
        .collect();
    obj([
        ("type", text("object")),
        ("additionalProperties", Bool(false)),
        ("properties", Object(properties)),
        (
            "required",
            Array(message.fields.iter().map(|f| text(&f.name)).collect()),
        ),
    ])
}

fn problem() -> Json {
    let string = || obj([("type", text("string"))]);
    obj([
        ("type", text("object")),
        (
            "properties",
            obj([
                ("type", string()),
                ("title", string()),
                ("status", obj([("type", text("integer"))])),
                ("code", string()),
            ]),
        ),
        (
            "required",
            Array(
                ["type", "title", "status", "code"]
                    .into_iter()
                    .map(text)
                    .collect(),
            ),
        ),
    ])
}

fn content(media: &str, schema: &str) -> Json {
    let reference = format!("#/components/schemas/{schema}");
    obj([(media, obj([("schema", obj([("$ref", text(&reference))]))]))])
}

fn responses(service: &Service, method: &Method) -> Json {
    let mut responses = Map::new();
    responses.insert(
        "200".into(),
        obj([
            ("description", text("OK")),
            ("content", content("application/json", &method.output)),
        ]),
    );
    let mut codes = BTreeMap::<u16, Vec<Json>>::new();
    for error in service.errors_for(method) {
        if let Some(status) = error.http {
            codes.entry(status).or_default().push(text(&error.case));
        }
    }
    for (status, errors) in codes {
        responses.insert(
            status.to_string(),
            obj([
                ("description", text("Application error")),
                ("x-paca-errors", Array(errors)),
                ("content", content("application/problem+json", "_Problem")),
            ]),
        );
    }
    responses.insert(
        "default".into(),
        obj([
            ("description", text("Request or server error")),
            ("content", content("application/problem+json", "_Problem")),
        ]),
    );
    Object(responses)
}

// Keep the operation identifier stable across source renames and reordering.
// A doubled separator marks a path field. Literal segments escape punctuation
// and the escape marker, so "/a-b", "/a/b" and "/a_b" remain distinct.
fn operation_id(verb: &str, path: &str) -> String {
    let mut id = verb.to_ascii_lowercase();
    for part in path.split('/').skip(1) {
        id.push('_');
        if let Some(name) = part.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
            id.push('_');
            id.push_str(name);
        } else {
            for b in part.bytes() {
                if b.is_ascii_alphanumeric() && b != b'Z' {
                    id.push(b as char);
                } else {
                    write!(id, "Z{b:02X}").unwrap();
                }
            }
        }
    }
    id
}

fn operation(service: &Service, method: &Method, input: &Message, verb: &str, id: String) -> Json {
    let mut fields = Map::from([
        ("operationId".into(), Json::Text(id)),
        ("tags".into(), Array(vec![text(&service.name)])),
        ("x-paca-handler".into(), text(&method.handler)),
        ("responses".into(), responses(service, method)),
    ]);
    if verb == "POST" {
        fields.insert(
            "requestBody".into(),
            obj([
                ("required", Bool(true)),
                ("content", content("application/json", &input.name)),
            ]),
        );
    } else {
        let params = input
            .fields
            .iter()
            .map(|field| {
                obj([
                    ("name", text(&field.name)),
                    ("in", text("path")),
                    ("required", Bool(true)),
                    ("schema", field_schema(field)),
                ])
            })
            .collect();
        fields.insert("parameters".into(), Array(params));
    }
    Object(fields)
}

impl Program {
    pub(super) fn openapi(&self) -> Result<String> {
        let messages = self
            .contract
            .messages
            .iter()
            .map(|m| (m.name.as_str(), m))
            .collect::<BTreeMap<_, _>>();
        let mut routes = BTreeMap::<String, Map>::new();
        let mut schemas = Map::new();
        for service in &self.contract.services {
            for method in &service.methods {
                let Transport::Http { verb, path } = &method.transport else {
                    continue;
                };
                for name in [&method.input, &method.output] {
                    schemas
                        .entry(name.clone())
                        .or_insert_with(|| definition(messages[name.as_str()]));
                }
                let id = operation_id(verb, path);
                let entry = operation(service, method, messages[method.input.as_str()], verb, id);
                routes
                    .entry(path.clone())
                    .or_default()
                    .insert(verb.to_ascii_lowercase(), entry);
            }
        }
        if routes.is_empty() {
            return Err(Diagnostic::new(
                "E0505",
                Span::default(),
                "OpenAPI 문서에는 http 경로가 필요합니다.",
            ));
        }
        schemas.insert("_Problem".into(), problem());
        let paths = routes
            .into_iter()
            .map(|(path, map)| (path, Object(map)))
            .collect();
        let title = self.contract.package.as_deref().unwrap_or("Paca");
        let version = title
            .rsplit('.')
            .next()
            .filter(|s| {
                s.strip_prefix('v')
                    .is_some_and(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()))
            })
            .unwrap_or("unversioned");
        Ok(obj([
            ("openapi", text("3.1.1")),
            (
                "info",
                obj([("title", text(title)), ("version", text(version))]),
            ),
            ("paths", Object(paths)),
            ("components", obj([("schemas", Object(schemas))])),
        ])
        .pretty())
    }
}
