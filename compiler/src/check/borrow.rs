//! A loan lasts through the call, including evaluation of its later arguments.
//! Fields share their root's loan. References cannot be stored in Paca values.
use super::*;

fn conflict(name: &Name) -> Diagnostic {
    Diagnostic::new(
        "E0402",
        name.span,
        format!(
            "'{}' 대여와 충돌하는 사용입니다. 이전 호출이나 비교가 끝난 뒤 사용하세요.",
            name.text
        ),
    )
}

impl Locals {
    pub(super) fn take(&mut self, name: &Name) -> Result<()> {
        let local = self.0.get_mut(&name.text).ok_or_else(|| unknown(name))?;
        if local.loan.is_some() {
            return Err(conflict(name));
        }
        if local.borrowed {
            return Err(Diagnostic::new(
                "E0404",
                name.span,
                format!("대여한 '{}'의 소유권을 가져올 수 없습니다.", name.text),
            ));
        }
        local.moved = true;
        Ok(())
    }

    pub(super) fn read(&self, name: &Name) -> Result<Type> {
        let local = self.get(name)?;
        if local.moved {
            return Err(Diagnostic::new(
                "E0401",
                name.span,
                format!("이미 이동한 값 '{}'을 다시 사용할 수 없습니다.", name.text),
            ));
        }
        if local.loan == Some(Passing::Exclusive) {
            return Err(conflict(name));
        }
        Ok(local.ty.clone())
    }

    // Borrowing an already shared value is valid. Restore its earlier loan
    // after a nested call without releasing another argument's protection.
    pub(super) fn borrow<'a>(
        &mut self,
        name: &'a Name,
        passing: Passing,
    ) -> Result<(&'a str, Option<Passing>)> {
        let local = self.0.get_mut(&name.text).ok_or_else(|| unknown(name))?;
        if passing == Passing::Exclusive && !local.mutable {
            return Err(Diagnostic::new(
                "E0405",
                name.span,
                format!(
                    "'{}'을 수정하려면 var 지역 값이나 &var 인자가 필요합니다.",
                    name.text
                ),
            ));
        }
        if local.loan == Some(Passing::Exclusive)
            || (passing == Passing::Exclusive && local.loan.is_some())
        {
            return Err(conflict(name));
        }
        let previous = local.loan.replace(passing);
        Ok((&name.text, previous))
    }

    pub(super) fn release(&mut self, (name, previous): (&str, Option<Passing>)) {
        self.0.get_mut(name).unwrap().loan = previous;
    }
}

impl Checker<'_, '_> {
    pub(super) fn arguments(
        &mut self,
        f: &Function,
        args: &[Expr],
        locals: &mut Locals,
    ) -> Result<()> {
        let mut held = Vec::new();
        for (arg, param) in args.iter().zip(&f.params) {
            let (passing, target) = match &arg.kind {
                ExprKind::Borrow(mode, value) => (*mode, value.as_ref()),
                _ => (Passing::Value, arg),
            };
            if passing != param.passing {
                let expected = match param.passing {
                    Passing::Value => "값",
                    Passing::Shared => "읽기 대여(&)",
                    Passing::Exclusive => "수정 대여(&var)",
                };
                return Err(Diagnostic::new(
                    "E0405",
                    arg.span,
                    format!(
                        "'{}' 인자에는 {expected} 전달이 필요합니다.",
                        param.name.text
                    ),
                ));
            }
            if passing == Passing::Value {
                self.expr(target, locals, Some(&param.ty), Use::Move)?;
            } else {
                self.expr(target, locals, Some(&param.ty), Use::Read)?;
                let name = place(target).ok_or_else(|| {
                    Diagnostic::new("E0405", arg.span, "지역 값이나 필드만 대여할 수 있습니다.")
                })?;
                held.push(locals.borrow(name, passing)?);
            }
        }
        for loan in held.into_iter().rev() {
            locals.release(loan);
        }
        Ok(())
    }
}
