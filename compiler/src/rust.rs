//! Emit Rust only from a checked module. Paca names and Rust keywords never share a namespace.
use crate::NativeCode;
use crate::{
    Entry, Program,
    ast::*,
    diagnostic::{Diagnostic, Result, Span},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
};
mod web;

impl Type {
    fn rust(&self) -> String {
        match self {
            Self::Unit => "()".into(),
            Self::Bool => "bool".into(),
            Self::I32 => "i32".into(),
            Self::I64 => "i64".into(),
            Self::Text => "String".into(),
            Self::Bytes => "Vec<u8>".into(),
            Self::Named(name) => format!("T_{name}"),
            Self::Option(inner) => format!("Option<{}>", inner.rust()),
            Self::Secret(_) | Self::Fallible(..) => unreachable!("unchecked type"),
        }
    }
}

impl Passing {
    fn rust_prefix(self) -> &'static str {
        match self {
            Self::Value => "",
            Self::Shared => "&",
            Self::Exclusive => "&mut ",
        }
    }
}

impl Program {
    pub fn rust_source(&self, entry: Entry) -> Result<NativeCode> {
        let web = entry == Entry::Main && !self.contract.services.is_empty();
        let main = match entry {
            Entry::Main if web => self.server_main(),
            Entry::Main => {
                self.require_entry()?;
                "fn main() { f_main() }\n".into()
            }
            Entry::Tests => self.test_harness()?,
        };
        let mut code = String::from(
            "#![forbid(unsafe_code)]\n#![allow(non_snake_case, dead_code, unused, non_camel_case_types)]\n",
        );
        if web {
            self.wire_structs(&mut code);
        }
        for r in &self.module.records {
            if web && r.message {
                continue;
            }
            writeln!(code, "#[derive(PartialEq,Eq)]\nstruct T_{} {{", r.name.text).unwrap();
            for f in &r.fields {
                writeln!(code, "p_{}: {},", f.name.text, f.ty.rust()).unwrap();
            }
            code.push_str("}\n");
        }
        for e in &self.module.enums {
            writeln!(
                code,
                "#[derive(PartialEq,Eq,Clone,Copy)]\nenum T_{} {{",
                e.name.text
            )
            .unwrap();
            for case in &e.cases {
                writeln!(code, "V_{},", case.text).unwrap();
            }
            code.push_str("}\n");
        }
        for f in &self.module.functions {
            let params = f
                .params
                .iter()
                .map(|p| {
                    format!(
                        "v_{}: {}{}",
                        p.name.text,
                        p.passing.rust_prefix(),
                        p.ty.rust()
                    )
                })
                .collect::<Vec<_>>()
                .join(", ");
            let result = match &f.fails {
                Some(error) => format!("Result<{},T_{}>", f.result.rust(), error.text),
                None => f.result.rust(),
            };
            writeln!(code, "fn f_{}({params}) -> {result} {{", f.name.text).unwrap();
            let body = FunctionBody {
                literals: &self.literals,
                borrowed: f
                    .params
                    .iter()
                    .filter(|p| p.passing != Passing::Value)
                    .map(|p| p.name.text.as_str())
                    .collect(),
            };
            body.block(&mut code, &f.body, f.fails.is_some());
            code.push_str("}\n");
        }
        code.push_str(&main);
        Ok(NativeCode { source: code, web })
    }

    fn test_harness(&self) -> Result<String> {
        let mut tests = String::new();
        for f in &self.module.functions {
            let name = &f.name.text;
            if !name
                .strip_prefix("test")
                .and_then(|s| s.as_bytes().first())
                .is_some_and(u8::is_ascii_uppercase)
            {
                continue;
            }
            if !f.params.is_empty() || f.result != Type::Bool || f.fails.is_some() {
                return Err(Diagnostic::new(
                    "E0209",
                    f.name.span,
                    "테스트는 func testName() -> bool 형식으로 선언하세요.",
                ));
            }
            writeln!(tests, "({name:?}, f_{name}),").unwrap();
        }
        if tests.is_empty() {
            return Err(Diagnostic::new(
                "E0209",
                Span::default(),
                "테스트가 없습니다. func testName() -> bool 함수를 추가하세요.",
            ));
        }
        Ok(format!(
            r#"fn main() -> std::process::ExitCode {{
    let tests: &[(&str, fn() -> bool)] = &[{tests}];
    let mut failed = 0;
    for (name, test) in tests {{
        if test() {{
            println!("ok {{name}}");
        }} else {{
            println!("FAILED {{name}}");
            failed += 1;
        }}
    }}
    println!("{{}} passed, {{}} failed", tests.len() - failed, failed);
    std::process::ExitCode::from(u8::from(failed != 0))
}}
"#
        ))
    }
}
struct FunctionBody<'a> {
    literals: &'a BTreeMap<usize, Type>,
    borrowed: BTreeSet<&'a str>,
}

impl FunctionBody<'_> {
    fn local(&self, name: &Name) -> String {
        if self.borrowed.contains(name.text.as_str()) {
            format!("(*v_{})", name.text)
        } else {
            format!("v_{}", name.text)
        }
    }

    fn block(&self, out: &mut String, body: &[Statement], fallible: bool) {
        for statement in body {
            match &statement.kind {
                StatementKind::Bind {
                    mutable,
                    name,
                    value,
                    ..
                } => {
                    let mutable = if *mutable { "mut " } else { "" };
                    writeln!(out, "let {mutable}v_{} = {};", name.text, self.expr(value)).unwrap();
                }
                StatementKind::Assign(name, value) => {
                    writeln!(out, "{} = {};", self.local(name), self.expr(value)).unwrap()
                }
                StatementKind::Call(call) => writeln!(out, "{};", self.expr(call)).unwrap(),
                StatementKind::Return(value) => {
                    let text = self.expr(value);
                    if fallible {
                        writeln!(out, "return Ok({text});").unwrap();
                    } else {
                        writeln!(out, "return {text};").unwrap();
                    }
                }
                StatementKind::If(test, yes, no) => {
                    writeln!(out, "if {} {{", self.expr(test)).unwrap();
                    self.block(out, yes, fallible);
                    if !no.is_empty() {
                        out.push_str("} else {\n");
                        self.block(out, no, fallible);
                    }
                    out.push_str("}\n");
                }
                StatementKind::Fail(variant) => {
                    writeln!(out, "return Err({});", variant.rust()).unwrap()
                }
                StatementKind::Match(value, arms) => {
                    writeln!(out, "match {} {{", self.expr(value)).unwrap();
                    for arm in arms {
                        writeln!(out, "{} => {{", arm.pattern.rust()).unwrap();
                        self.block(out, &arm.body, fallible);
                        out.push_str("},\n");
                    }
                    out.push_str("}\n");
                }
            }
        }
    }

    fn expr(&self, value: &Expr) -> String {
        match &value.kind {
            ExprKind::Int(text) => format!(
                "{}{}",
                text.parse::<i64>().unwrap(),
                self.literals[&value.span.start].rust()
            ),
            // Debug formatting quotes the payload as data including escapes and delimiters.
            ExprKind::Text(text) => format!("String::from({text:?})"),
            ExprKind::Bool(value) => value.to_string(),
            ExprKind::Name(name) => self.local(name),
            ExprKind::Borrow(passing, target) => {
                format!("{}{}", passing.rust_prefix(), self.expr(target))
            }
            ExprKind::Group(inner) => format!("({})", self.expr(inner)),
            ExprKind::Not(inner) => format!("(!{})", self.expr(inner)),
            ExprKind::Logic { and, terms } => {
                let op = if *and { " && " } else { " || " };
                let terms = terms
                    .iter()
                    .map(|e| self.expr(e))
                    .collect::<Vec<_>>()
                    .join(op);
                format!("({terms})")
            }
            ExprKind::Compare(left, op, right) => {
                format!("({} {op} {})", self.expr(left), self.expr(right))
            }
            ExprKind::Call {
                name,
                args,
                propagate,
            } => {
                if let Some(op) = crate::arithmetic::operation(&name.text) {
                    let receiver = self.expr(&args[0]);
                    let rhs = args.get(1).map(|v| self.expr(v)).unwrap_or_default();
                    return format!("({receiver}).{}({rhs})", op.method);
                }
                let args = args
                    .iter()
                    .map(|arg| self.expr(arg))
                    .collect::<Vec<_>>()
                    .join(", ");
                if name.text == "print" {
                    format!("println!(\"{{}}\", {args})")
                } else {
                    format!(
                        "f_{}({args}){}",
                        name.text,
                        if *propagate { "?" } else { "" }
                    )
                }
            }
            ExprKind::Some(inner) => format!("Some({})", self.expr(inner)),
            ExprKind::None => format!("None::<{}>", self.literals[&value.span.start].rust()),
            ExprKind::Variant(v) => v.rust(),
            ExprKind::Field(base, names) => {
                let mut path = self.expr(base);
                for name in names {
                    write!(path, ".p_{}", name.text).unwrap();
                }
                path
            }
            ExprKind::Init(name, fields) => {
                let fields = fields
                    .iter()
                    .map(|(name, expr)| format!("p_{}: {}", name.text, self.expr(expr)))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("(T_{} {{ {fields} }})", name.text)
            }
        }
    }
}

impl Variant {
    fn rust(&self) -> String {
        format!("T_{}::V_{}", self.owner.text, self.item.text)
    }
}

impl Pattern {
    fn rust(&self) -> String {
        let capture = |name: &Name| {
            if name.text == "_" {
                "_".to_owned()
            } else {
                format!("v_{}", name.text)
            }
        };
        match self {
            Self::Ok(name) => format!("Ok({})", capture(name)),
            Self::Some(name) => format!("Some({})", capture(name)),
            Self::None => "None".into(),
            Self::Err(variant) => format!("Err({})", variant.rust()),
            Self::Variant(variant) => variant.rust(),
        }
    }
}
