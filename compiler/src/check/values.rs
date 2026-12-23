use super::*;
use std::collections::BTreeSet;

impl Checker<'_, '_> {
    pub(super) fn initializer(
        &mut self,
        name: &Name,
        fields: &[(Name, Expr)],
        locals: &mut Locals,
    ) -> Result<Type> {
        let record = *self
            .symbols
            .records
            .get(name.text.as_str())
            .ok_or_else(|| unknown(name))?;
        let mut seen = BTreeSet::new();
        for (field, value) in fields {
            if !seen.insert(&field.text) {
                return Err(duplicate(field));
            }
            let member = record
                .fields
                .iter()
                .find(|f| f.name.text == field.text)
                .ok_or_else(|| unknown(field))?;
            self.expr(value, locals, Some(&member.ty), Use::Move)?;
        }
        if let Some(missing) = record.fields.iter().find(|f| !seen.contains(&f.name.text)) {
            return Err(Diagnostic::new(
                "E0208",
                name.span,
                format!(
                    "{} 초기화에 '{}' 필드가 필요합니다.",
                    name.text, missing.name.text
                ),
            ));
        }
        Ok(Type::Named(name.text.clone()))
    }

    pub(super) fn field(
        &mut self,
        base: &Expr,
        names: &[Name],
        locals: &mut Locals,
        usage: Use,
    ) -> Result<Type> {
        let mut ty = self.expr(base, locals, None, Use::Read)?;
        for name in names {
            let Type::Named(record) = ty else {
                return Err(Diagnostic::new(
                    "E0208",
                    name.span,
                    "필드는 record 또는 message에서 읽을 수 있습니다.",
                ));
            };
            let field = self
                .symbols
                .records
                .get(record.as_str())
                .and_then(|r| r.fields.iter().find(|f| f.name.text == name.text))
                .ok_or_else(|| unknown(name))?;
            ty = field.ty.clone();
        }
        // A move out of a non-copy field currently consumes the containing record.
        if usage.consumes()
            && !self.symbols.is_copy(&ty)
            && let Some(root) = place(base)
        {
            locals.0.get_mut(&root.text).unwrap().moved = true;
        }
        Ok(ty)
    }

    pub(super) fn call_result(
        &self,
        f: &Function,
        name: &Name,
        propagate: bool,
        usage: Use,
    ) -> Result<Type> {
        if propagate {
            let (Some(source), Some(target)) = (&f.fails, &self.function.fails) else {
                return Err(Diagnostic::new(
                    "E0302",
                    name.span,
                    "try를 쓰려면 호출한 함수와 현재 함수에 같은 fails 타입이 필요합니다.",
                ));
            };
            if source.text != target.text {
                return Err(Diagnostic::new(
                    "E0302",
                    name.span,
                    format!(
                        "{} 오류를 {}로 전파할 수 없습니다. match로 처리하세요.",
                        source.text, target.text
                    ),
                ));
            }
        } else if let Some(error) = &f.fails {
            if usage == Use::Select {
                return Ok(Type::Fallible(
                    Box::new(f.result.clone()),
                    error.text.clone(),
                ));
            }
            return Err(Diagnostic::new(
                "E0301",
                name.span,
                format!(
                    "{} 호출의 {} 오류를 try 또는 match로 처리하세요.",
                    name.text, error.text
                ),
            ));
        }
        Ok(f.result.clone())
    }
}

impl Symbols<'_> {
    pub(super) fn is_copy(&self, ty: &Type) -> bool {
        match ty {
            Type::Bool | Type::I32 | Type::I64 => true,
            Type::Named(name) => self.enums.contains_key(name.as_str()),
            Type::Option(inner) => self.is_copy(inner),
            _ => false,
        }
    }
}
