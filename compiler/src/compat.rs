//! Compare two checked contracts, independently of implementation details and declaration order.
use crate::{
    Program,
    ast::{Mapping, Record},
    contract::{Contract, Method, Service, Transport},
    diagnostic::{Diagnostic, Result, Span},
};
use std::collections::{BTreeMap, BTreeSet};

type PublicMethods<'a> = BTreeMap<String, (&'a Service, &'a Method)>;

fn methods(api: &Contract) -> PublicMethods<'_> {
    let mut out = BTreeMap::new();
    for service in &api.services {
        for method in &service.methods {
            let key = match &method.transport {
                Transport::Http { verb, path } => format!("{verb} {path}"),
                Transport::Grpc { rpc } => format!("grpc {}/{rpc}", service.name),
            };
            out.insert(key, (service, method));
        }
    }
    out
}

fn statuses<'a>(service: &'a Service, method: &'a Method) -> BTreeMap<&'a str, String> {
    service
        .errors_for(method)
        .map(|e| {
            let status = match method.transport {
                Transport::Http { .. } => e.http.unwrap().to_string(),
                Transport::Grpc { .. } => e.grpc.clone().unwrap(),
            };
            (e.case.as_str(), status)
        })
        .collect()
}

impl Program {
    /// Check the current source against a previous published .paca snapshot.
    pub fn compatible_with(&self, previous: &Program) -> Result<()> {
        let (old, new) = (&previous.contract, &self.contract);
        if old.messages.is_empty() {
            return Err(Diagnostic::new(
                "E0505",
                Span::default(),
                "비교 기준에 message 선언이 필요합니다.",
            ));
        }
        if old.package != new.package {
            return Err(Diagnostic::new(
                "E0601",
                Span::default(),
                "공개 패키지 이름이 변경되었습니다.",
            ));
        }
        let old_methods = methods(old);
        let mut json = BTreeSet::new();
        for (_, method) in old_methods.values() {
            if matches!(method.transport, Transport::Http { .. }) {
                json.insert(&method.input);
                json.insert(&method.output);
            }
        }
        let records = self
            .module
            .records
            .iter()
            .filter(|r| r.message)
            .map(|r| (&r.name.text, r))
            .collect::<BTreeMap<_, _>>();
        for message in &old.messages {
            let Some(current) = records.get(&message.name) else {
                return Err(Diagnostic::new(
                    "E0601",
                    Span::default(),
                    format!(
                        "공개 메시지 '{}'이 삭제되거나 이름이 바뀌었습니다.",
                        message.name
                    ),
                ));
            };
            fields(message, current, json.contains(&message.name))?;
        }
        let new_methods = methods(new);
        for (key, (old_s, old_m)) in old_methods {
            let Some(&(new_s, new_m)) = new_methods.get(&key) else {
                return Err(Diagnostic::new(
                    "E0603",
                    Span::default(),
                    format!("'{key}' 경로가 삭제되거나 변경되었습니다."),
                ));
            };
            let span = self.method_span(new_s, new_m);
            if old_m.input != new_m.input || old_m.output != new_m.output {
                return Err(Diagnostic::new(
                    "E0603",
                    span,
                    format!("'{key}'의 요청 또는 응답 타입이 변경되었습니다."),
                ));
            }
            let before = statuses(old_s, old_m);
            let after = statuses(new_s, new_m);
            if let Some(case) = before
                .keys()
                .chain(after.keys())
                .find(|case| before.get(*case) != after.get(*case))
            {
                let from = before.get(case).map_or("없음", String::as_str);
                let to = after.get(case).map_or("없음", String::as_str);
                return Err(Diagnostic::new(
                    "E0604",
                    span,
                    format!("'{key}'의 '{case}' 오류 응답이 변경되었습니다. {from} → {to}"),
                ));
            }
        }
        Ok(())
    }

    fn method_span(&self, service: &Service, method: &Method) -> Span {
        let source = self
            .module
            .services
            .iter()
            .find(|s| s.name.text == service.name)
            .unwrap();
        source
            .mappings
            .iter()
            .find_map(|m| match (m, &method.transport) {
                (Mapping::Http { method, path, .. }, Transport::Http { verb, path: url })
                    if method.text == *verb && path.text == *url =>
                {
                    Some(path.span)
                }
                (Mapping::Grpc { rpc, .. }, Transport::Grpc { rpc: name }) if rpc.text == *name => {
                    Some(rpc.span)
                }
                _ => None,
            })
            .unwrap_or(source.name.span)
    }
}

fn fields(old: &crate::contract::Message, new: &Record, strict_json: bool) -> Result<()> {
    let name = &old.name;
    let mut current = BTreeMap::new();
    let mut tags = BTreeMap::new();
    for field in &new.fields {
        let tag = field.tag.as_ref().unwrap();
        current.insert(&field.name.text, field);
        tags.insert(tag.text.parse::<u32>().unwrap(), field);
    }
    for prior in &old.fields {
        let key = &prior.name;
        if let Some(reused) = tags.get(&prior.number)
            && reused.name.text != *key
        {
            return Err(Diagnostic::new(
                "E0602",
                reused.name.span,
                format!(
                    "{name}.{key}의 필드 번호 {}를 '{}'에 재사용할 수 없습니다.",
                    prior.number, reused.name.text
                ),
            ));
        }
        let Some(field) = current.remove(key) else {
            return Err(Diagnostic::new(
                "E0602",
                new.name.span,
                format!("기존 필드 '{name}.{key}'가 삭제되었습니다."),
            ));
        };
        let tag = field.tag.as_ref().unwrap();
        if tag.text.parse::<u32>().unwrap() != prior.number {
            return Err(Diagnostic::new(
                "E0602",
                tag.span,
                format!(
                    "'{name}.{key}'의 필드 번호가 변경되었습니다. {} → {}",
                    prior.number, tag.text
                ),
            ));
        }
        if field.ty != prior.ty {
            return Err(Diagnostic::new(
                "E0602",
                field.name.span,
                format!("기존 필드 '{name}.{key}'의 타입이 바뀌었습니다."),
            ));
        }
    }
    // Old POST inputs and old response consumers reject unknown keys. Every current
    // JSON field is required, while proto3 scalars can be omitted by older clients.
    if strict_json && let Some((key, field)) = current.first_key_value() {
        return Err(Diagnostic::new(
            "E0602",
            field.name.span,
            format!("기존 HTTP 계약에 필수 필드 '{name}.{key}'를 추가할 수 없습니다."),
        ));
    }
    Ok(())
}
