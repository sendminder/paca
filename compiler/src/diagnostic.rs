use std::fmt::Write;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

#[derive(Debug)]
pub struct Diagnostic {
    pub code: &'static str,
    pub span: Span,
    pub message: String,
    pub types: Option<(String, String)>,
}

pub type Result<T> = std::result::Result<T, Diagnostic>;

impl Diagnostic {
    pub fn new(code: &'static str, span: Span, message: impl Into<String>) -> Self {
        Self {
            code,
            span,
            message: message.into(),
            types: None,
        }
    }

    pub fn mismatch(span: Span, expected: &str, actual: &str, message: impl Into<String>) -> Self {
        Self {
            types: Some((expected.into(), actual.into())),
            ..Self::new("E0201", span, message)
        }
    }

    /// All offsets refer to the original bytes, including CR in CRLF.
    pub fn render(&self, path: &str, input: &[u8], json: bool) -> String {
        let Span { start, end } = self.span;
        if json {
            let mut output = format!(
                r#"{{"schema":1,"code":"{}","severity":"error","path":{},"start":{},"end":{}"#,
                self.code,
                quote(path),
                start,
                end
            );
            if let Some((expected, actual)) = &self.types {
                write!(
                    &mut output,
                    r#","expected":{},"actual":{}"#,
                    quote(expected),
                    quote(actual)
                )
                .unwrap();
            }
            write!(&mut output, r#","message":{}}}"#, quote(&self.message)).unwrap();
            return output;
        }
        let before = &input[..start.min(input.len())];
        let line = before.iter().filter(|&&c| c == b'\n').count() + 1;
        let row = before.rsplit(|&c| c == b'\n').next().unwrap_or_default();
        let column = String::from_utf8_lossy(row).chars().count() + 1;
        format!("{path}:{line}:{column} {} {}", self.code, self.message)
    }
}

pub fn quote(text: &str) -> String {
    let mut out = String::from("\"");
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '\n' => out.push_str("\\n"),
            c if c < ' ' => write!(out, "\\u{:04x}", c as u32).unwrap(),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escaping_is_json_not_rust_source() {
        assert_eq!(
            quote("\0\u{8}\t\n\r\"\\한글"),
            r#""\u0000\u0008\t\n\r\"\\한글""#
        );
    }
}
