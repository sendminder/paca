use super::*;
use std::collections::BTreeSet;

impl Checker<'_, '_> {
    pub(super) fn selection(
        &mut self,
        value: &Expr,
        arms: &[Arm],
        locals: &mut Locals,
    ) -> Result<bool> {
        let ty = self.expr(value, locals, None, Use::Select)?;
        let mut missing = BTreeSet::new();
        match &ty {
            Type::Fallible(_, error) => {
                missing.insert("Ok".into());
                for case in &self.symbols.enums[error.as_str()].cases {
                    missing.insert(format!("Err({error}.{})", case.text));
                }
            }
            Type::Option(_) => {
                missing.insert("Some".into());
                missing.insert("None".into());
            }
            Type::Named(name) if self.symbols.enums.contains_key(name.as_str()) => {
                for case in &self.symbols.enums[name.as_str()].cases {
                    missing.insert(format!("{name}.{}", case.text));
                }
            }
            _ => {
                return Err(Diagnostic::new(
                    "E0304",
                    value.span,
                    "match 대상은 실패 가능한 호출, Option 또는 enum이어야 합니다.",
                ));
            }
        }
        let mut all_return = true;
        let initial = locals.clone();
        for arm in arms {
            let mut branch = initial.clone();
            let key = match (&ty, &arm.pattern) {
                (Type::Fallible(inner, _), Pattern::Ok(name)) => {
                    capture(&mut branch, "Ok", name, inner)?
                }
                (Type::Option(inner), Pattern::Some(name)) => {
                    capture(&mut branch, "Some", name, inner)?
                }
                (Type::Option(_), Pattern::None) => "None".into(),
                (Type::Fallible(_, owner), Pattern::Err(v)) if owner == &v.owner.text => {
                    self.symbols.variant(v)?;
                    format!("Err({owner}.{})", v.item.text)
                }
                (Type::Named(owner), Pattern::Variant(v)) if owner == &v.owner.text => {
                    self.symbols.variant(v)?;
                    format!("{owner}.{}", v.item.text)
                }
                _ => {
                    return Err(Diagnostic::new(
                        "E0304",
                        arm.span,
                        format!("{}에 맞지 않는 case입니다.", ty.label()),
                    ));
                }
            };
            if !missing.remove(&key) {
                return Err(Diagnostic::new(
                    "E0304",
                    arm.span,
                    format!("'{key}' 분기가 이미 있습니다."),
                ));
            }
            if !self.block(&arm.body, &mut branch)? {
                locals.merge(&branch, all_return);
                all_return = false;
            }
        }
        if let Some(key) = missing.first() {
            return Err(Diagnostic::new(
                "E0303",
                value.span,
                format!("match에 '{key}' 분기가 필요합니다."),
            ));
        }
        Ok(all_return)
    }
}

fn capture(locals: &mut Locals, key: &str, name: &Name, ty: &Type) -> Result<String> {
    if name.text != "_" {
        locals.declare(name, ty.clone(), false)?;
    }
    Ok(key.into())
}
