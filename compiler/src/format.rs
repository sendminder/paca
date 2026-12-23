//! Format whitespace between tokens. Strings and comments are copied from source spans.
use crate::{
    MAX_SOURCE_BYTES,
    diagnostic::{Diagnostic, Result, Span},
    lexer::{Token, lex},
    parse,
};

pub fn format_source(input: &[u8]) -> Result<String> {
    parse(input)?;
    let source = std::str::from_utf8(input).expect("validated by parser");
    let tokens = lex(source)?;
    let mut writer = Formatter::default();
    let mut end = 0;
    for &token in &tokens {
        if token.text == "\n" {
            continue;
        }
        writer.token(token, &source[end..token.span.start]);
        end = token.span.end;
        if writer.out.len() > MAX_SOURCE_BYTES {
            return Err(Diagnostic::new(
                "E0102",
                token.span,
                "포맷 결과가 입력 파일 크기 한도를 초과합니다.",
            ));
        }
    }
    let formatted = writer.out;
    // Includes all significant newlines. Never publish a token-changing transformation.
    if lex(&formatted)?
        .iter()
        .map(|t| t.text)
        .ne(tokens.iter().map(|t| t.text))
    {
        return Err(Diagnostic::new(
            "E0901",
            Span::default(),
            "포맷 후 토큰이 달라졌습니다. 원본을 유지합니다.",
        ));
    }
    Ok(formatted)
}

#[derive(Default)]
struct Formatter<'a> {
    out: String,
    previous: &'a str,
    braces: usize,
    parens: usize,
    generics: usize,
    mapping: &'a str,
}

impl<'a> Formatter<'a> {
    fn newline(&mut self, blank: bool) {
        if self.out.is_empty() {
            return;
        }
        if !self.out.ends_with('\n') {
            self.out.push('\n');
        }
        if blank && !self.out.ends_with("\n\n") {
            self.out.push('\n');
        }
    }

    fn indent(&mut self, depth: usize) {
        if self.out.ends_with('\n') {
            for _ in 0..depth {
                self.out.push_str("    ");
            }
        }
    }

    fn token(&mut self, token: Token<'a>, gap: &str) {
        let text = token.text;
        let depth = self.braces + self.parens;
        let mut blank = (depth == 0 && !text.is_empty() && gap.contains('\n'))
            || (text == "on" && matches!(self.mapping, "http" | "grpc"));
        // Comments occupy the lexer gaps, including gaps inside argument lists.
        for (index, line) in gap.lines().enumerate() {
            let comment = line.trim_matches([' ', '\t']);
            if comment.is_empty() {
                continue;
            }
            debug_assert!(comment.starts_with("//"));
            if index == 0 && !self.out.is_empty() {
                self.out.push(' ');
            } else {
                self.newline(blank);
                self.indent(depth);
                blank = false;
            }
            self.out.push_str(comment);
            self.newline(false);
        }
        if text.is_empty() {
            self.newline(false);
            return;
        }
        if self.previous == "{" || text == "}" || gap.contains('\n') {
            self.newline(blank);
        }
        if text == "}" {
            self.braces -= 1;
        }
        if text == ")" {
            self.parens -= 1;
        }
        let generic_open = text == "<" && matches!(self.previous, "Option" | "Secret");
        let generic_close = text == ">" && self.generics > 0;
        if self.out.ends_with('\n') {
            self.indent(self.braces + self.parens);
        } else if !self.out.is_empty() && !generic_open && !generic_close && self.needs_space(text)
        {
            self.out.push(' ');
        }
        self.out.push_str(text);
        if generic_open {
            self.generics += 1;
        }
        if generic_close {
            self.generics -= 1;
        }
        match text {
            "{" => {
                self.braces += 1;
                self.mapping = "";
            }
            "(" => self.parens += 1,
            "http" | "grpc" | "on" if gap.contains('\n') || self.previous == "{" => {
                self.mapping = text
            }
            _ => {}
        }
        self.previous = text;
    }

    fn needs_space(&self, text: &str) -> bool {
        if matches!(text, ")" | "," | "." | ":")
            || matches!(self.previous, "(" | "." | "&" | "-")
            || (self.previous == "<" && self.generics > 0)
        {
            return false;
        }
        if text == "(" {
            return matches!(
                self.previous,
                "if" | "match"
                    | "not"
                    | "return"
                    | "and"
                    | "or"
                    | ","
                    | ":"
                    | "="
                    | "=="
                    | "!="
                    | "<"
                    | ">"
                    | "<="
                    | ">="
            );
        }
        true
    }
}
