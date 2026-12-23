//! A write-only JSON tree. Object keys are sorted for reproducible schema diffs.
use crate::diagnostic::quote;
use std::collections::BTreeMap;

pub(super) type Map = BTreeMap<String, Json>;

pub(super) enum Json {
    Object(Map),
    Array(Vec<Json>),
    Text(String),
    Bool(bool),
    Number(i64),
}

pub(super) fn text(value: &str) -> Json {
    Json::Text(value.into())
}

pub(super) fn obj<const N: usize>(fields: [(&str, Json); N]) -> Json {
    Json::Object(
        fields
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect(),
    )
}

impl Json {
    pub fn pretty(&self) -> String {
        let mut out = String::new();
        self.write(&mut out, 0);
        out.push('\n');
        out
    }

    fn write(&self, out: &mut String, depth: usize) {
        let line = |out: &mut String, indent: usize| {
            out.push('\n');
            for _ in 0..indent {
                out.push_str("  ");
            }
        };
        match self {
            Self::Object(fields) => {
                out.push('{');
                for (idx, (key, val)) in fields.iter().enumerate() {
                    if idx > 0 {
                        out.push(',');
                    }
                    line(out, depth + 1);
                    out.push_str(&quote(key));
                    out.push_str(": ");
                    val.write(out, depth + 1);
                }
                if !fields.is_empty() {
                    line(out, depth);
                }
                out.push('}');
            }
            Self::Array(items) => {
                out.push('[');
                for (idx, val) in items.iter().enumerate() {
                    if idx > 0 {
                        out.push(',');
                    }
                    line(out, depth + 1);
                    val.write(out, depth + 1);
                }
                if !items.is_empty() {
                    line(out, depth);
                }
                out.push(']');
            }
            Self::Text(s) => out.push_str(&quote(s)),
            Self::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Self::Number(n) => out.push_str(&n.to_string()),
        }
    }
}
