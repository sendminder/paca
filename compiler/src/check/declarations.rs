use super::*;
use std::collections::BTreeSet;

#[derive(Default)]
pub(super) struct Symbols<'a> {
    pub functions: BTreeMap<&'a str, &'a Function>,
    pub records: BTreeMap<&'a str, &'a Record>,
    pub enums: BTreeMap<&'a str, &'a Enumeration>,
}

impl<'a> Symbols<'a> {
    pub fn collect(module: &'a Module) -> Result<Self> {
        let mut symbols = Self::default();
        for e in &module.enums {
            if symbols.enums.insert(&e.name.text, e).is_some() {
                return Err(duplicate(&e.name));
            }
            unique(e.cases.iter())?;
        }
        for r in &module.records {
            if symbols.enums.contains_key(r.name.text.as_str())
                || symbols.records.insert(&r.name.text, r).is_some()
            {
                return Err(duplicate(&r.name));
            }
            unique(r.fields.iter().map(|field| &field.name))?;
        }
        let mut sizes = BTreeMap::new();
        for r in &module.records {
            for field in &r.fields {
                symbols.validate(&field.ty, field.name.span)?;
            }
            symbols.record_size(r, &mut sizes, 0)?;
        }
        for f in &module.functions {
            let name = f.name.text.as_str();
            if name == "print"
                || crate::arithmetic::operation(name).is_some()
                || symbols.functions.insert(name, f).is_some()
            {
                return Err(duplicate(&f.name));
            }
            if name == "main" && (!f.params.is_empty() || f.result != Type::Unit) {
                return Err(Diagnostic::new(
                    "E0205",
                    f.name.span,
                    "진입점은 func main() 형식으로 선언하세요.",
                ));
            }
            if let Some(error) = &f.fails
                && !symbols.enums.contains_key(error.text.as_str())
            {
                return Err(Diagnostic::new(
                    "E0302",
                    error.span,
                    "fails에는 선언된 enum 오류 타입이 필요합니다.",
                ));
            }
            symbols.validate(&f.result, f.name.span)?;
            for param in &f.params {
                symbols.validate(&param.ty, param.name.span)?;
            }
        }
        Ok(symbols)
    }

    pub fn validate(&self, ty: &Type, span: Span) -> Result<()> {
        match ty {
            Type::Named(name) => {
                if !self.records.contains_key(name.as_str())
                    && !self.enums.contains_key(name.as_str())
                {
                    return Err(Diagnostic::new(
                        "E0204",
                        span,
                        format!("'{name}' 타입을 찾을 수 없습니다."),
                    ));
                }
            }
            Type::Option(inner) => self.validate(inner, span)?,
            Type::Secret(_) => return Err(unsupported(span)),
            _ => {}
        }
        Ok(())
    }

    pub fn variant(&self, variant: &Variant) -> Result<Type> {
        let e = self
            .enums
            .get(variant.owner.text.as_str())
            .ok_or_else(|| unknown(&variant.owner))?;
        if !e.cases.iter().any(|item| item.text == variant.item.text) {
            return Err(unknown(&variant.item));
        }
        Ok(Type::Named(variant.owner.text.clone()))
    }

    // Record fields and Option payloads are stored inline. Check cycles and the expanded
    // layout before asking the backend to construct even a single value of this type.
    fn record_size(
        &self,
        r: &'a Record,
        cache: &mut BTreeMap<&'a str, Option<(usize, usize)>>,
        depth: usize,
    ) -> Result<(usize, usize)> {
        if let Some(entry) = cache.get(r.name.text.as_str()) {
            return entry.ok_or_else(|| {
                Diagnostic::new(
                    "E0208",
                    r.name.span,
                    "레코드가 자기 자신을 필드로 포함할 수 없습니다.",
                )
            });
        }
        let limit = || {
            Diagnostic::new(
                "E0102",
                r.name.span,
                "레코드의 중첩 깊이나 전체 필드 수가 너무 큽니다.",
            )
        };
        if depth >= 32 {
            return Err(limit());
        }
        cache.insert(&r.name.text, None);
        let (mut size, mut height) = (1, 1);
        for field in &r.fields {
            let mut ty = &field.ty;
            let mut wrappers = 0;
            while let Type::Option(inner) = ty {
                wrappers += 1;
                ty = inner;
                size += 1;
            }
            if let Type::Named(name) = ty
                && let Some(next) = self.records.get(name.as_str())
            {
                let (count, h) = self.record_size(next, cache, depth + 1)?;
                size += count;
                height = height.max(h + 1 + wrappers);
            } else {
                size += 1;
            }
            height = height.max(1 + wrappers);
            if size > 2048 || height > 32 {
                return Err(limit());
            }
        }
        cache.insert(&r.name.text, Some((size, height)));
        Ok((size, height))
    }
}

fn unique<'a>(items: impl Iterator<Item = &'a Name>) -> Result<()> {
    let mut seen = BTreeSet::new();
    for name in items {
        if !seen.insert(&name.text) {
            return Err(duplicate(name));
        }
    }
    Ok(())
}
