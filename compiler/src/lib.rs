pub mod ast;
pub mod diagnostic;
mod lexer;
mod parser;

use diagnostic::{Diagnostic, Result, Span};
pub const MAX_SOURCE_BYTES: usize = 1024 * 1024;

#[derive(Debug, PartialEq)]
pub struct Program {
    pub output: String,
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

// Initial semantic subset. The syntax-only entry accepts the entire draft.
pub fn check(input: &[u8]) -> Result<Program> {
    use ast::{ExprKind, StatementKind, Type};
    let module = parse(input)?;
    let unsupported = |span| {
        Diagnostic::new(
            "E0103",
            span,
            "초기 컴파일러는 main 함수의 단일 출력문만 지원합니다.",
        )
    };
    let [main] = module.functions.as_slice() else {
        return Err(unsupported(Span::default()));
    };
    if main.name.text != "main"
        || !main.params.is_empty()
        || main.result != Type::Unit
        || module.package.is_some()
        || !module.records.is_empty()
        || !module.services.is_empty()
        || !module.enums.is_empty()
    {
        return Err(unsupported(main.name.span));
    }
    let [statement] = main.body.as_slice() else {
        return Err(unsupported(main.name.span));
    };
    let StatementKind::Call(call) = &statement.kind else {
        return Err(unsupported(statement.span));
    };
    let ExprKind::Call { name, args, .. } = &call.kind else {
        return Err(unsupported(call.span));
    };
    let [arg] = args.as_slice() else {
        return Err(unsupported(name.span));
    };
    if name.text != "print" {
        return Err(unsupported(name.span));
    }
    match &arg.kind {
        ExprKind::Text(text) => Ok(Program {
            output: text.clone(),
        }),
        ExprKind::Int(value) if value.parse::<i64>().is_err() => Err(Diagnostic::new(
            "E0202",
            arg.span,
            "i64 범위를 초과한 정수입니다.",
        )),
        ExprKind::Int(_) => Err(Diagnostic::mismatch(
            arg.span,
            "string",
            "i64",
            "print에는 문자열이 필요합니다.",
        )),
        _ => Err(unsupported(arg.span)),
    }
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
