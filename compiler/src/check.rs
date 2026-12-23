//! A module is lowered only after all signatures and control-flow paths have been checked.
use crate::{
    Program,
    ast::*,
    diagnostic::{Diagnostic, Result, Span},
};
use std::collections::BTreeMap;

impl Type {
    fn label(&self) -> String {
        match self {
            Self::Unit => "()".into(),
            Self::Bool => "bool".into(),
            Self::I32 => "i32".into(),
            Self::I64 => "i64".into(),
            Self::Text => "string".into(),
            Self::Bytes => "bytes".into(),
            Self::Named(name) => name.clone(),
            Self::Option(t) => format!("Option<{}>", t.label()),
            Self::Secret(t) => format!("Secret<{}>", t.label()),
        }
    }
    fn is_number(&self) -> bool {
        matches!(self, Self::I32 | Self::I64)
    }
    fn is_copy(&self) -> bool {
        self.is_number() || *self == Self::Bool
    }
}

fn unsupported(span: Span) -> Diagnostic {
    Diagnostic::new("E0103", span, "이 기능은 아직 문법 검사만 지원합니다.")
}

fn mismatch(span: Span, expected: &Type, actual: &Type) -> Diagnostic {
    let (expected, actual) = (expected.label(), actual.label());
    Diagnostic::mismatch(
        span,
        &expected,
        &actual,
        format!("{expected} 값이 필요하지만 {actual} 값이 주어졌습니다."),
    )
}

fn duplicate(name: &Name) -> Diagnostic {
    Diagnostic::new(
        "E0203",
        name.span,
        format!("'{}' 이름이 이미 선언되었습니다.", name.text),
    )
}

fn unknown(name: &Name) -> Diagnostic {
    Diagnostic::new(
        "E0204",
        name.span,
        format!("'{}' 이름을 찾을 수 없습니다.", name.text),
    )
}

fn supported(ty: &Type, span: Span) -> Result<()> {
    match ty {
        Type::Unit | Type::Bool | Type::I32 | Type::I64 | Type::Text | Type::Bytes => Ok(()),
        _ => Err(unsupported(span)),
    }
}

#[derive(Default)]
struct Symbols<'a> {
    functions: BTreeMap<&'a str, &'a Function>,
}

pub fn analyze(module: Module) -> Result<Program> {
    let mut symbols = Symbols::default();
    if let Some(name) = module
        .records
        .first()
        .map(|r| &r.name)
        .or_else(|| module.enums.first().map(|e| &e.name))
        .or_else(|| module.services.first().map(|s| &s.name))
    {
        return Err(unsupported(name.span));
    }
    for f in &module.functions {
        let name = f.name.text.as_str();
        if name == "print" || symbols.functions.insert(name, f).is_some() {
            return Err(duplicate(&f.name));
        }
        if name == "main" && (!f.params.is_empty() || f.result != Type::Unit) {
            return Err(Diagnostic::new(
                "E0205",
                f.name.span,
                "진입점은 func main() 형식으로 선언하세요.",
            ));
        }
        if let Some(error) = &f.fails {
            return Err(unsupported(error.span));
        }
        supported(&f.result, f.name.span)?;
        for param in &f.params {
            supported(&param.ty, param.name.span)?;
        }
    }
    let mut literals = BTreeMap::new();
    for f in &module.functions {
        let mut locals = Locals::default();
        for param in &f.params {
            locals.declare(&param.name, param.ty.clone(), false)?;
        }
        let mut checker = Checker {
            function: f,
            symbols: &symbols,
            literals: &mut literals,
        };
        if !checker.block(&f.body, &mut locals)? && f.result != Type::Unit {
            return Err(Diagnostic::new(
                "E0206",
                f.name.span,
                "값을 반환하지 않는 실행 경로가 있습니다.",
            ));
        }
    }
    Ok(Program { module, literals })
}

#[derive(Clone)]
struct Local {
    ty: Type,
    mutable: bool,
    moved: bool,
}

#[derive(Clone, Default)]
struct Locals(BTreeMap<String, Local>);

impl Locals {
    fn declare(&mut self, name: &Name, ty: Type, mutable: bool) -> Result<()> {
        if self.0.contains_key(&name.text) {
            return Err(duplicate(name));
        }
        if self.0.len() >= 1024 {
            return Err(Diagnostic::new(
                "E0102",
                name.span,
                "한 범위의 지역 값이 1024개를 초과합니다.",
            ));
        }
        self.0.insert(
            name.text.clone(),
            Local {
                ty,
                mutable,
                moved: false,
            },
        );
        Ok(())
    }

    fn get(&self, name: &Name) -> Result<&Local> {
        self.0.get(&name.text).ok_or_else(|| unknown(name))
    }

    // A parent binding is usable after a branch only when it is live on all continuing paths.
    fn join(&mut self, yes: &Self, no: &Self, yes_returns: bool, no_returns: bool) {
        for (name, local) in &mut self.0 {
            local.moved = (!yes_returns && yes.0[name].moved) || (!no_returns && no.0[name].moved);
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Use {
    Read,
    Move,
    Discard,
}

struct Checker<'a, 'b> {
    function: &'a Function,
    symbols: &'a Symbols<'a>,
    literals: &'b mut BTreeMap<usize, Type>,
}

impl Checker<'_, '_> {
    fn block(&mut self, body: &[Statement], locals: &mut Locals) -> Result<bool> {
        let mut returns = false;
        for stmt in body {
            if returns {
                return Err(Diagnostic::new(
                    "E0206",
                    stmt.span,
                    "이 문장에는 도달할 수 없습니다.",
                ));
            }
            match &stmt.kind {
                StatementKind::Bind {
                    mutable,
                    name,
                    ty,
                    value,
                } => {
                    if let Some(t) = ty {
                        supported(t, name.span)?;
                    }
                    let actual = self.expr(value, locals, ty.as_ref(), Use::Move)?;
                    locals.declare(name, actual, *mutable)?;
                }
                StatementKind::Assign(name, value) => {
                    let local = locals.get(name)?;
                    if !local.mutable {
                        return Err(Diagnostic::new(
                            "E0207",
                            name.span,
                            "불변 값에 대입할 수 없습니다. 변경할 지역 값은 var로 선언하세요.",
                        ));
                    }
                    let ty = local.ty.clone();
                    self.expr(value, locals, Some(&ty), Use::Move)?;
                    locals.0.get_mut(&name.text).unwrap().moved = false;
                }
                StatementKind::Call(call) => {
                    self.expr(call, locals, Some(&Type::Unit), Use::Discard)?;
                }
                StatementKind::Return(value) => {
                    if self.function.result == Type::Unit {
                        return Err(Diagnostic::new(
                            "E0206",
                            stmt.span,
                            "반환 타입이 없는 함수에서 값을 반환할 수 없습니다.",
                        ));
                    }
                    self.expr(value, locals, Some(&self.function.result), Use::Move)?;
                    returns = true;
                }
                StatementKind::If(test, yes, no) => {
                    self.expr(test, locals, Some(&Type::Bool), Use::Move)?;
                    let (mut left, mut right) = (locals.clone(), locals.clone());
                    let left_returns = self.block(yes, &mut left)?;
                    let right_returns = self.block(no, &mut right)?;
                    locals.join(&left, &right, left_returns, right_returns);
                    returns = left_returns && right_returns;
                }
                _ => return Err(unsupported(stmt.span)),
            }
        }
        Ok(returns)
    }

    fn expr(
        &mut self,
        expr: &Expr,
        locals: &mut Locals,
        hint: Option<&Type>,
        usage: Use,
    ) -> Result<Type> {
        let ty = self.infer(expr, locals, hint, usage)?;
        if ty == Type::Unit && usage != Use::Discard {
            return Err(Diagnostic::new(
                "E0201",
                expr.span,
                "반환값이 없는 호출을 값으로 사용할 수 없습니다.",
            ));
        }
        if let Some(expected) = hint
            && expected != &ty
        {
            return Err(mismatch(expr.span, expected, &ty));
        }
        Ok(ty)
    }

    fn infer(
        &mut self,
        expr: &Expr,
        locals: &mut Locals,
        hint: Option<&Type>,
        usage: Use,
    ) -> Result<Type> {
        Ok(match &expr.kind {
            ExprKind::Int(digits) => {
                let ty = if hint == Some(&Type::I32) {
                    Type::I32
                } else {
                    Type::I64
                };
                if (ty == Type::I32 && digits.parse::<i32>().is_err())
                    || digits.parse::<i64>().is_err()
                {
                    return Err(Diagnostic::new(
                        "E0202",
                        expr.span,
                        format!("{} 범위를 초과한 정수입니다.", ty.label()),
                    ));
                }
                self.literals.insert(expr.span.start, ty.clone());
                ty
            }
            ExprKind::Bool(_) => Type::Bool,
            ExprKind::Text(_) => Type::Text,
            ExprKind::Group(inner) => self.expr(inner, locals, hint, usage)?,
            ExprKind::Name(name) => {
                let local = locals.0.get_mut(&name.text).ok_or_else(|| unknown(name))?;
                if local.moved {
                    return Err(Diagnostic::new(
                        "E0401",
                        name.span,
                        format!("이미 이동한 값 '{}'을 다시 사용할 수 없습니다.", name.text),
                    ));
                }
                local.moved = usage == Use::Move && !local.ty.is_copy();
                local.ty.clone()
            }
            ExprKind::Not(value) => {
                self.expr(value, locals, Some(&Type::Bool), Use::Move)?;
                Type::Bool
            }
            ExprKind::Logic { terms, .. } => {
                // A move even in a skipped term can make the value unavailable afterwards.
                for term in terms {
                    self.expr(term, locals, Some(&Type::Bool), Use::Move)?;
                }
                Type::Bool
            }
            ExprKind::Compare(a, op, b) => {
                // A literal carries no effects, so infer its type from the other side first.
                let ty = if is_literal(a) {
                    let ty = self.expr(b, locals, None, Use::Read)?;
                    self.expr(a, locals, Some(&ty), Use::Read)?
                } else {
                    let ty = self.expr(a, locals, None, Use::Read)?;
                    self.expr(b, locals, Some(&ty), Use::Read)?;
                    if let Some(name) = place(a)
                        && locals.get(name)?.moved
                    {
                        return Err(Diagnostic::new(
                            "E0402",
                            name.span,
                            "비교 중인 값을 동시에 이동할 수 없습니다.",
                        ));
                    }
                    ty
                };
                if !ty.is_number() && !matches!(op.as_str(), "==" | "!=") {
                    return Err(Diagnostic::new(
                        "E0201",
                        expr.span,
                        "순서 비교에는 정수가 필요합니다.",
                    ));
                }
                Type::Bool
            }
            ExprKind::Call {
                name,
                args,
                propagate,
            } => {
                if *propagate {
                    return Err(unsupported(name.span));
                }
                if name.text == "print" {
                    let [arg] = args.as_slice() else {
                        return Err(arity(name, 1, args.len()));
                    };
                    let actual = self.expr(arg, locals, None, Use::Read)?;
                    if actual != Type::Text {
                        return Err(Diagnostic::mismatch(
                            arg.span,
                            "string",
                            &actual.label(),
                            "print에는 문자열이 필요합니다.",
                        ));
                    }
                    return Ok(Type::Unit);
                }
                let f = *self
                    .symbols
                    .functions
                    .get(name.text.as_str())
                    .ok_or_else(|| unknown(name))?;
                if name.text == "main" {
                    return Err(Diagnostic::new(
                        "E0205",
                        name.span,
                        "진입점은 직접 호출할 수 없습니다.",
                    ));
                }
                if args.len() != f.params.len() {
                    return Err(arity(name, f.params.len(), args.len()));
                }
                for (arg, param) in args.iter().zip(&f.params) {
                    self.expr(arg, locals, Some(&param.ty), Use::Move)?;
                }
                f.result.clone()
            }
            _ => return Err(unsupported(expr.span)),
        })
    }
}

fn arity(name: &Name, expected: usize, actual: usize) -> Diagnostic {
    Diagnostic::new(
        "E0205",
        name.span,
        format!(
            "{} 함수에 인자 {expected}개가 필요하지만 {actual}개가 주어졌습니다.",
            name.text
        ),
    )
}

fn is_literal(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Int(_) => true,
        ExprKind::Group(inner) => is_literal(inner),
        _ => false,
    }
}

fn place(expr: &Expr) -> Option<&Name> {
    match &expr.kind {
        ExprKind::Name(name) => Some(name),
        ExprKind::Group(inner) | ExprKind::Field(inner, _) => place(inner),
        _ => None,
    }
}
