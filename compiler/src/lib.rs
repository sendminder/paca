mod arithmetic;
pub mod ast;
mod check;
mod compat;
pub mod contract;
pub mod diagnostic;
mod format;
pub use format::format_source;
#[doc(hidden)]
pub mod json;
mod lexer;
mod parser;
mod rust;
mod schema;
pub use schema::Schema;

use diagnostic::{Diagnostic, Result, Span};
pub const MAX_SOURCE_BYTES: usize = 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    Main,
    Tests,
}

#[derive(Debug)]
pub struct NativeCode {
    pub source: String,
    pub web: bool,
}

#[derive(Debug)]
pub struct Program {
    module: ast::Module,
    contract: contract::Contract,
    literals: std::collections::BTreeMap<usize, ast::Type>,
}

impl Program {
    pub fn contract(&self) -> &contract::Contract {
        &self.contract
    }

    pub fn functions(&self) -> &[ast::Function] {
        &self.module.functions
    }

    pub fn require_entry(&self) -> Result<()> {
        if !self.contract.services.is_empty()
            || self.module.functions.iter().any(|f| f.name.text == "main")
        {
            return Ok(());
        }
        Err(Diagnostic::new(
            "E0205",
            Span::default(),
            "실행하려면 func main() 진입점이 필요합니다.",
        ))
    }
}

pub fn parse(input: &[u8]) -> Result<ast::Module> {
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
    parser::parse(source)
}

pub fn check(input: &[u8]) -> Result<Program> {
    check::analyze(parse(input)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hello_and_diagnostic_match_manual() {
        check(include_bytes!("../../examples/hello.paca"))
            .unwrap()
            .require_entry()
            .unwrap();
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
