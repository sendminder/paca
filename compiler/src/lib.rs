pub mod diagnostic;
mod lexer;

use diagnostic::{Diagnostic, Result, Span};
use lexer::{Token, decode, lex};

pub const MAX_SOURCE_BYTES: usize = 1024 * 1024;

#[derive(Debug, PartialEq)]
pub struct Program {
    pub output: String,
}

struct Parser<'a> {
    tokens: Vec<Token<'a>>,
    at: usize,
}

impl<'a> Parser<'a> {
    fn current(&self) -> Token<'a> {
        self.tokens[self.at]
    }
    fn take(&mut self) -> Token<'a> {
        let token = self.current();
        if !token.text.is_empty() {
            self.at += 1;
        }
        token
    }
    fn expect(&mut self, text: &str) -> Result<()> {
        let token = self.current();
        if token.text != text {
            let message = if text.is_empty() {
                "프로그램 끝에 불필요한 코드가 있습니다.".into()
            } else {
                format!("이 위치에 '{text}' 토큰이 필요합니다.")
            };
            return Err(Diagnostic::new("E0101", token.span, message));
        }
        self.take();
        Ok(())
    }
    fn parse(&mut self) -> Result<Program> {
        for text in ["func", "main", "(", ")", "{", "print", "("] {
            self.expect(text)?;
        }
        let arg = self.take();
        let integer = arg.text.as_bytes().first().is_some_and(u8::is_ascii_digit);
        if !integer && !arg.text.starts_with('"') {
            return Err(Diagnostic::new(
                "E0101",
                arg.span,
                "문자열 또는 정수 리터럴이 필요합니다.",
            ));
        }
        for text in [")", "}", ""] {
            self.expect(text)?;
        }
        if integer {
            if arg.text.parse::<i64>().is_err() {
                return Err(Diagnostic::new(
                    "E0202",
                    arg.span,
                    "i64 범위를 초과한 정수입니다.",
                ));
            }
            return Err(Diagnostic::mismatch(
                arg.span,
                "string",
                "i64",
                "print에는 문자열이 필요합니다.",
            ));
        }
        Ok(Program {
            output: decode(arg),
        })
    }
}

pub fn check(input: &[u8]) -> Result<Program> {
    if input.len() > MAX_SOURCE_BYTES {
        return Err(Diagnostic::new(
            "E0102",
            Span::default(),
            "입력 파일이 1 MiB를 초과합니다.",
        ));
    }
    let source = std::str::from_utf8(input).map_err(|error| {
        let start = error.valid_up_to();
        let end = error.error_len().map_or(input.len(), |len| start + len);
        Diagnostic::new("E0001", Span { start, end }, "UTF-8 파일이 필요합니다.")
    })?;
    Parser {
        tokens: lex(source)?,
        at: 0,
    }
    .parse()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hello_and_diagnostic_match_manual() {
        assert_eq!(
            check(include_bytes!("../../examples/hello.paca"))
                .unwrap()
                .output,
            "Hello, Paca!"
        );
        let input = b"func main() { print(42) }";
        let err = check(input).unwrap_err();
        let expected = err.render("bad.paca", input, true);
        assert!(
            include_str!("../../docs/DEVELOPMENT_PLAN.md")
                .lines()
                .any(|line| line == expected),
            "{expected}"
        );
    }

    #[test]
    fn invalid_programs() {
        for (text, code) in [
            ("", "E0101"),
            ("funcmain() { print(\"x\") }", "E0101"),
            ("func main() { print(9223372036854775808) }", "E0202"),
            ("func main() { print(42) }", "E0201"),
            ("func main() { print(1 }", "E0101"),
            ("func main() { print(\"two\") } func main() {}", "E0101"),
            ("func main() { print(\"\t\") }", "E0002"),
        ] {
            assert_eq!(check(text.as_bytes()).unwrap_err().code, code, "{text}");
        }
        assert_eq!(check(&[255]).unwrap_err().code, "E0001");
        assert_eq!(
            check(&vec![b' '; MAX_SOURCE_BYTES + 1]).unwrap_err().code,
            "E0102"
        );
        assert_eq!(check(&vec![b'('; 150_000]).unwrap_err().code, "E0102");
    }

    #[test]
    fn truncated_inputs_do_not_panic() {
        let sample = "// 🦙\r\nfunc main() {\nprint(\"한글 \\n\")\n}".as_bytes();
        for i in 0..sample.len() {
            assert!(check(&sample[..i]).is_err());
        }
        assert!(check(sample).is_ok());
    }
}
