use crate::diagnostic::{Diagnostic, Result, Span};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Token<'a> {
    pub text: &'a str,
    pub span: Span,
}

const MAX_TOKENS: usize = 131_072;

pub fn lex(source: &str) -> Result<Vec<Token<'_>>> {
    let bytes = source.as_bytes();
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut newline = None;
    let mut i = 0;
    while i < bytes.len() {
        let start = i;
        let byte = bytes[i];
        i += 1;
        match byte {
            b' ' | b'\t' => continue,
            b'/' if bytes.get(i) == Some(&b'/') => {
                while i < bytes.len() && !matches!(bytes[i], b'\n' | b'\r') {
                    i += 1;
                }
                continue;
            }
            b'\n' | b'\r' => {
                if byte == b'\r' {
                    if bytes.get(i) != Some(&b'\n') {
                        return Err(Diagnostic::new(
                            "E0101",
                            Span { start, end: i },
                            "줄바꿈은 LF 또는 CRLF를 사용하세요.",
                        ));
                    }
                    i += 1;
                }
                if depth == 0
                    && !out.is_empty()
                    && !matches!(out.last(), Some(Token { text: "{", .. }))
                {
                    newline.get_or_insert(Token {
                        text: "\n",
                        span: Span { start, end: i },
                    });
                }
                continue;
            }
            b'a'..=b'z' | b'A'..=b'Z' | b'_' => {
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
            }
            b'0'..=b'9' => {
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
            }
            b'"' => i = string_end(source, start)?,
            b'(' => depth += 1,
            b')' => depth = depth.saturating_sub(1),
            b'=' | b'!' | b'<' | b'>' if bytes.get(i) == Some(&b'=') => i += 1,
            b'-' if bytes.get(i) == Some(&b'>') => i += 1,
            b'-' | b'&' | b'{' | b'}' | b':' | b',' | b'.' | b'=' | b'<' | b'>' => {}
            _ => {
                let ch = source[start..].chars().next().unwrap();
                let span = Span {
                    start,
                    end: start + ch.len_utf8(),
                };
                return Err(Diagnostic::new(
                    "E0101",
                    span,
                    format!("사용할 수 없는 문자 {ch:?}"),
                ));
            }
        }
        let token = Token {
            text: &source[start..i],
            span: Span { start, end: i },
        };
        if let Some(nl) = newline.take()
            && token.text != "}"
        {
            out.push(nl);
        }
        if out.len() >= MAX_TOKENS {
            return Err(Diagnostic::new(
                "E0102",
                token.span,
                "토큰이 너무 많습니다. 소스를 나누세요.",
            ));
        }
        out.push(token);
    }
    out.push(Token {
        text: "",
        span: Span { start: i, end: i },
    });
    Ok(out)
}

fn string_end(source: &str, start: usize) -> Result<usize> {
    let mut chars = source[start + 1..].char_indices();
    while let Some((offset, c)) = chars.next() {
        let pos = start + 1 + offset;
        match c {
            '"' => return Ok(pos + 1),
            '\\' => match chars.next() {
                Some((_, '"' | '\\' | 'n' | 't' | 'r')) => {}
                Some((_, bad)) => {
                    return Err(Diagnostic::new(
                        "E0002",
                        Span {
                            start: pos,
                            end: pos + 1 + bad.len_utf8(),
                        },
                        "지원하지 않는 이스케이프입니다.",
                    ));
                }
                None => break,
            },
            _ if c.is_control() => {
                return Err(Diagnostic::new(
                    "E0002",
                    Span {
                        start: pos,
                        end: pos + c.len_utf8(),
                    },
                    "문자열 안의 제어 문자는 이스케이프하세요.",
                ));
            }
            _ => {}
        }
    }
    Err(Diagnostic::new(
        "E0002",
        Span {
            start,
            end: start + 1,
        },
        "문자열의 닫는 큰따옴표가 필요합니다.",
    ))
}

/// Only called on a complete string token from lex().
pub(crate) fn decode(token: Token<'_>) -> String {
    let mut chars = token.text[1..token.text.len() - 1].chars();
    let mut value = String::new();
    while let Some(c) = chars.next() {
        value.push(if c == '\\' {
            match chars.next().unwrap() {
                'n' => '\n',
                't' => '\t',
                'r' => '\r',
                other => other,
            }
        } else {
            c
        });
    }
    value
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_and_significant_newlines() {
        let text = "// 파카 🦙\r\nfunc main() {\n print(  // many\n \"//\"\n )\r\n\r\n x\n}";
        let tokens = lex(text).unwrap();
        assert_eq!(
            tokens.iter().map(|t| t.text).collect::<Vec<_>>(),
            [
                "func", "main", "(", ")", "{", "print", "(", "\"//\"", ")", "\n", "x", "}", ""
            ]
        );
        for token in tokens {
            let input = &text[token.span.start..token.span.end];
            assert_eq!(input.replace("\r\n", "\n"), token.text);
        }
    }

    #[test]
    fn handles_escapes_and_utf8() {
        let token = lex(r#""안녕 🦙 \\ \" \t \r \n {} //""#).unwrap()[0];
        assert_eq!(decode(token), "안녕 🦙 \\ \" \t \r \n {} //");
        for bad in ["\"bad", "\"broken\\", "\"\\테\"", "\"\n\"", "\"\u{80}\""] {
            assert_eq!(lex(bad).unwrap_err().code, "E0002");
        }
    }
}
