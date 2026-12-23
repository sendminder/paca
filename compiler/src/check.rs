//! A module is lowered only after all signatures and control-flow paths have been checked.
use crate::{
    Program,
    ast::*,
    diagnostic::{Diagnostic, Result, Span},
};
use std::collections::BTreeMap;
mod borrow;
mod budget;
mod declarations;
mod selection;
mod service;
mod values;
use declarations::Symbols;

impl Type {
    pub fn label(&self) -> String {
        match self {
            Self::Unit => "()".into(),
            Self::Bool => "bool".into(),
            Self::I32 => "i32".into(),
            Self::I64 => "i64".into(),
            Self::Text => "string".into(),
            Self::Bytes => "bytes".into(),
            Self::Named(name) => name.clone(),
            Self::Option(t) => format!("Option<{}>", t.label()),
            Self::Fallible(t, e) => format!("{} fails {e}", t.label()),
            Self::Secret(t) => format!("Secret<{}>", t.label()),
        }
    }
    fn is_number(&self) -> bool {
        matches!(self, Self::I32 | Self::I64)
    }
    fn option_depth(&self) -> usize {
        let mut ty = self;
        let mut depth = 0;
        while let Self::Option(inner) = ty {
            ty = inner;
            depth += 1;
        }
        depth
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

pub fn analyze(module: Module) -> Result<Program> {
    let symbols = Symbols::collect(&module)?;
    let contract = symbols.contract(&module)?;
    let mut literals = BTreeMap::new();
    let mut bodies = BTreeMap::new();
    for f in &module.functions {
        let mut locals = Locals::default();
        for param in &f.params {
            locals.declare(
                &param.name,
                param.ty.clone(),
                param.passing == Passing::Exclusive,
            )?;
            locals.0.get_mut(&param.name.text).unwrap().borrowed = param.passing != Passing::Value;
        }
        let mut checker = Checker {
            function: f,
            body: budget::Body::default(),
            expr_depth: 0,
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
        bodies.insert(f.name.text.as_str(), checker.body);
    }
    budget::validate(&contract, &symbols.functions, &bodies)?;
    Ok(Program {
        module,
        literals,
        contract,
    })
}

#[derive(Clone)]
struct Local {
    ty: Type,
    mutable: bool,
    moved: bool,
    borrowed: bool,
    loan: Option<Passing>,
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
                borrowed: false,
                loan: None,
            },
        );
        Ok(())
    }

    fn get(&self, name: &Name) -> Result<&Local> {
        self.0.get(&name.text).ok_or_else(|| unknown(name))
    }

    // A parent binding is usable after a branch only when it is live on all continuing paths.
    fn merge(&mut self, branch: &Self, first: bool) {
        for (name, local) in &mut self.0 {
            local.moved = (!first && local.moved) || branch.0[name].moved;
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Use {
    Read,
    Move,
    Discard,
    Select,
}

impl Use {
    fn consumes(self) -> bool {
        matches!(self, Self::Move | Self::Select)
    }
}

struct Checker<'a, 'b> {
    body: budget::Body,
    expr_depth: usize,
    function: &'a Function,
    symbols: &'a Symbols<'a>,
    literals: &'b mut BTreeMap<usize, Type>,
}

impl Checker<'_, '_> {
    fn block(&mut self, body: &[Statement], locals: &mut Locals) -> Result<bool> {
        let mut returns = false;
        for stmt in body {
            self.body.steps += 1;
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
                        self.symbols.validate(t, name.span)?;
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
                    if !left_returns {
                        locals.merge(&left, true);
                    }
                    if !right_returns {
                        locals.merge(&right, left_returns);
                    }
                    returns = left_returns && right_returns;
                }
                StatementKind::Fail(variant) => {
                    self.symbols.variant(variant)?;
                    if self.function.fails.as_ref().map(|n| &n.text) != Some(&variant.owner.text) {
                        return Err(Diagnostic::new(
                            "E0302",
                            variant.owner.span,
                            "fail 값이 함수의 fails 선언과 일치하지 않습니다.",
                        ));
                    }
                    returns = true;
                }
                StatementKind::Match(value, arms) => {
                    returns = self.selection(value, arms, locals)?
                }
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
        self.body.steps += 1;
        if self.expr_depth >= 64 {
            return Err(Diagnostic::new(
                "E0102",
                expr.span,
                "식의 연산 중첩 한도를 초과했습니다.",
            ));
        }
        self.expr_depth += 1;
        let ty = self.infer(expr, locals, hint, usage)?;
        self.expr_depth -= 1;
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
                let ty = locals.read(name)?;
                if usage.consumes() && !self.symbols.is_copy(&ty) {
                    locals.take(name)?;
                }
                ty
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
                let ty = if hint_needed(a) > hint_needed(b) {
                    let ty = self.expr(b, locals, None, Use::Read)?;
                    self.expr(a, locals, Some(&ty), Use::Read)?
                } else {
                    let ty = self.expr(a, locals, None, Use::Read)?;
                    let loan = place(a)
                        .map(|n| locals.borrow(n, Passing::Shared))
                        .transpose()?;
                    self.expr(b, locals, Some(&ty), Use::Read)?;
                    if let Some(loan) = loan {
                        locals.release(loan);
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
                if let Some(op) = crate::arithmetic::operation(&name.text) {
                    if *propagate {
                        return Err(Diagnostic::new(
                            "E0302",
                            name.span,
                            "정수 계산은 Option을 반환합니다. match에서 Some과 None을 처리하세요.",
                        ));
                    }
                    if args.len() != op.arity {
                        return Err(arity(name, op.arity, args.len()));
                    }
                    return self.arithmetic(args, locals, hint);
                }
                if name.text == "print" {
                    if *propagate {
                        return Err(Diagnostic::new(
                            "E0302",
                            name.span,
                            "print에 try를 사용할 수 없습니다.",
                        ));
                    }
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
                self.arguments(f, args, locals)?;
                self.body.calls.push(name.clone());
                self.call_result(f, name, *propagate, usage)?
            }
            ExprKind::Borrow(..) => {
                return Err(Diagnostic::new(
                    "E0405",
                    expr.span,
                    "대여 표기는 대여를 선언한 함수 인자에만 사용할 수 있습니다.",
                ));
            }
            ExprKind::Some(inner) => {
                let hint = match hint {
                    Some(Type::Option(t)) => Some(t.as_ref()),
                    _ => None,
                };
                let ty = self.expr(inner, locals, hint, Use::Move)?;
                if ty.option_depth() >= 48 {
                    return Err(Diagnostic::new(
                        "E0102",
                        expr.span,
                        "Option의 중첩 한도를 초과했습니다.",
                    ));
                }
                Type::Option(Box::new(ty))
            }
            ExprKind::None => {
                let Some(Type::Option(inner)) = hint else {
                    return Err(Diagnostic::new(
                        "E0201",
                        expr.span,
                        "None의 타입을 결정하려면 Option<T> 타입을 지정하세요.",
                    ));
                };
                self.literals.insert(expr.span.start, (**inner).clone());
                Type::Option(inner.clone())
            }
            ExprKind::Variant(variant) => self.symbols.variant(variant)?,
            ExprKind::Init(name, fields) => self.initializer(name, fields, locals)?,
            ExprKind::Field(base, name) => self.field(base, name, locals, usage)?,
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

// Only effect-free literal trees can be checked out of evaluation order.
fn integer_literal(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Int(_) => true,
        ExprKind::Group(inner) => integer_literal(inner),
        _ => false,
    }
}

fn hint_needed(expr: &Expr) -> u8 {
    match &expr.kind {
        ExprKind::Int(_) => 1,
        ExprKind::None => 2,
        ExprKind::Call { name, args, .. }
            if crate::arithmetic::operation(&name.text).is_some()
                && args.iter().all(integer_literal) =>
        {
            1
        }
        ExprKind::Some(inner) | ExprKind::Group(inner) => hint_needed(inner),
        _ => 0,
    }
}

fn place(expr: &Expr) -> Option<&Name> {
    match &expr.kind {
        ExprKind::Name(name) => Some(name),
        ExprKind::Group(inner) | ExprKind::Field(inner, _) => place(inner),
        _ => None,
    }
}
