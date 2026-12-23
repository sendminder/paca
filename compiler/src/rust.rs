//! Emit Rust only from a checked module. Paca names and Rust keywords never share a namespace.
use crate::{Program, ast::*};
use std::fmt::Write;

impl Type {
    fn rust(&self) -> String {
        match self {
            Self::Unit => "()".into(),
            Self::Bool => "bool".into(),
            Self::I32 => "i32".into(),
            Self::I64 => "i64".into(),
            Self::Text => "String".into(),
            Self::Bytes => "Vec<u8>".into(),
            _ => unreachable!("unchecked type"),
        }
    }
}

impl Program {
    pub fn rust_source(&self) -> String {
        let mut code = String::from(
            "#![forbid(unsafe_code)]\n#![allow(non_snake_case, dead_code, unused, non_camel_case_types)]\n",
        );
        for f in &self.module.functions {
            let params = f
                .params
                .iter()
                .map(|p| format!("v_{}: {}", p.name.text, p.ty.rust()))
                .collect::<Vec<_>>()
                .join(", ");
            writeln!(
                code,
                "fn f_{}({params}) -> {} {{",
                f.name.text,
                f.result.rust()
            )
            .unwrap();
            self.block(&mut code, &f.body);
            code.push_str("}\n");
        }
        code.push_str("fn main() { f_main() }\n");
        code
    }

    fn block(&self, out: &mut String, body: &[Statement]) {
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
                    writeln!(out, "v_{} = {};", name.text, self.expr(value)).unwrap()
                }
                StatementKind::Call(call) => writeln!(out, "{};", self.expr(call)).unwrap(),
                StatementKind::Return(value) => {
                    writeln!(out, "return {};", self.expr(value)).unwrap()
                }
                StatementKind::If(test, yes, no) => {
                    writeln!(out, "if {} {{", self.expr(test)).unwrap();
                    self.block(out, yes);
                    if !no.is_empty() {
                        out.push_str("} else {\n");
                        self.block(out, no);
                    }
                    out.push_str("}\n");
                }
                _ => unreachable!("unchecked statement"),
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
            ExprKind::Name(name) => format!("v_{}", name.text),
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
            ExprKind::Call { name, args, .. } => {
                let args = args
                    .iter()
                    .map(|arg| self.expr(arg))
                    .collect::<Vec<_>>()
                    .join(", ");
                if name.text == "print" {
                    format!("println!(\"{{}}\", {args})")
                } else {
                    format!("f_{}({args})", name.text)
                }
            }
            _ => unreachable!("unchecked expression"),
        }
    }
}
