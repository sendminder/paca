//! Resolve services once. A schema cannot silently omit a bad route or an unmapped error.
use super::*;
use crate::contract as wire;
use std::collections::BTreeSet;

const GRPC_ERRORS: [&str; 16] = [
    "CANCELLED",
    "UNKNOWN",
    "INVALID_ARGUMENT",
    "DEADLINE_EXCEEDED",
    "NOT_FOUND",
    "ALREADY_EXISTS",
    "PERMISSION_DENIED",
    "RESOURCE_EXHAUSTED",
    "FAILED_PRECONDITION",
    "ABORTED",
    "OUT_OF_RANGE",
    "UNIMPLEMENTED",
    "INTERNAL",
    "UNAVAILABLE",
    "DATA_LOSS",
    "UNAUTHENTICATED",
];

fn error(code: &'static str, at: &Name, message: impl Into<String>) -> Diagnostic {
    Diagnostic::new(code, at.span, message)
}

fn message(record: &Record) -> Result<wire::Message> {
    let mut numbers = BTreeSet::new();
    let mut fields = Vec::new();
    for field in &record.fields {
        let tag = field.tag.as_ref().expect("message fields are tagged");
        let number = tag.text.parse::<u32>().ok().filter(|n|(1..=536_870_911).contains(n) && !(19_000..=19_999).contains(n))
            .ok_or_else(||error("E0501",tag,"유효한 Protobuf 필드 번호가 필요합니다. 1~536870911 중 19000~19999를 제외하세요."))?;
        if !numbers.insert(number) {
            return Err(error(
                "E0501",
                tag,
                format!("필드 번호 {number}가 중복되었습니다."),
            ));
        }
        if !matches!(
            field.ty,
            Type::I32 | Type::I64 | Type::Text | Type::Bool | Type::Bytes
        ) {
            return Err(error(
                "E0501",
                &field.name,
                "message 필드에는 bool, i32, i64, string 또는 bytes를 사용하세요.",
            ));
        }
        fields.push(wire::Field {
            name: field.name.text.clone(),
            ty: field.ty.clone(),
            number,
        });
    }
    Ok(wire::Message {
        name: record.name.text.clone(),
        fields,
    })
}

impl Symbols<'_> {
    pub(super) fn contract(&self, module: &Module) -> Result<wire::Contract> {
        let messages = module
            .records
            .iter()
            .filter(|r| r.message)
            .map(message)
            .collect::<Result<Vec<_>>>()?;
        let mut services = Vec::new();
        let mut service_names = BTreeSet::new();
        let mut paths = Paths::default();
        for service in &module.services {
            let name = service.name.text.as_str();
            if self.record(name).is_some()
                || self.enums.contains_key(name)
                || !service_names.insert(name)
            {
                return Err(duplicate(&service.name));
            }
            if let Some(main) = self.functions.get("main") {
                return Err(error(
                    "E0502",
                    &main.name,
                    "service가 진입점인 파일에 main을 함께 선언할 수 없습니다.",
                ));
            }
            let mut methods = Vec::new();
            let mut used: BTreeMap<&str, Channels> = BTreeMap::new();
            let mut rpcs = BTreeSet::new();
            for mapping in &service.mappings {
                let handler = match mapping {
                    Mapping::Http { handler, .. } | Mapping::Grpc { handler, .. } => handler,
                    Mapping::Error { .. } => continue,
                };
                let Some(f) = self.functions.get(handler.text.as_str()) else {
                    return Err(error(
                        "E0502",
                        handler,
                        format!("'{}' 처리 함수를 찾을 수 없습니다.", handler.text),
                    ));
                };
                let signature = || {
                    error(
                        "E0502",
                        handler,
                        "처리 함수는 message 하나를 받아 message를 반환해야 합니다.",
                    )
                };
                let [arg] = f.params.as_slice() else {
                    return Err(signature());
                };
                let input = self.wire_type(&arg.ty).ok_or_else(signature)?;
                let output = self.wire_type(&f.result).ok_or_else(signature)?;
                let transport = match mapping {
                    Mapping::Http { method, path, .. } => {
                        paths.check(method, path, input)?;
                        wire::Transport::Http {
                            verb: method.text.clone(),
                            path: path.text.clone(),
                        }
                    }
                    Mapping::Grpc { rpc, .. } => {
                        if !rpcs.insert(&rpc.text) {
                            return Err(error(
                                "E0503",
                                rpc,
                                "서비스 안의 RPC 이름이 중복되었습니다.",
                            ));
                        }
                        wire::Transport::Grpc {
                            rpc: rpc.text.clone(),
                        }
                    }
                    Mapping::Error { .. } => unreachable!(),
                };
                if let Some(owner) = &f.fails {
                    let channels = used.entry(&owner.text).or_default();
                    match transport {
                        wire::Transport::Http { .. } => channels.http = true,
                        wire::Transport::Grpc { .. } => channels.grpc = true,
                    }
                }
                methods.push(wire::Method {
                    transport,
                    handler: handler.text.clone(),
                    input: input.name.text.clone(),
                    output: output.name.text.clone(),
                    error: f.fails.as_ref().map(|n| n.text.clone()),
                });
            }
            if methods.is_empty() {
                return Err(error(
                    "E0502",
                    &service.name,
                    "서비스에 하나 이상의 http 또는 grpc 경로가 필요합니다.",
                ));
            }
            let errors = self.errors(service, &used)?;
            services.push(wire::Service {
                name: name.into(),
                methods,
                errors,
            });
        }
        Ok(wire::Contract {
            package: module.package.clone(),
            messages,
            services,
        })
    }

    fn record(&self, name: &str) -> Option<&Record> {
        self.records.get(name).copied()
    }

    fn wire_type(&self, ty: &Type) -> Option<&Record> {
        if let Type::Named(name) = ty {
            self.record(name).filter(|r| r.message)
        } else {
            None
        }
    }

    fn errors(
        &self,
        service: &Service,
        used: &BTreeMap<&str, Channels>,
    ) -> Result<Vec<wire::Error>> {
        let mut seen = BTreeSet::new();
        let mut errors = Vec::new();
        for mapping in &service.mappings {
            let Mapping::Error {
                variant,
                http,
                grpc,
            } = mapping
            else {
                continue;
            };
            let owner = variant.owner.text.as_str();
            let case = variant.item.text.as_str();
            let Some(channels) = used.get(owner) else {
                return Err(error(
                    "E0504",
                    &variant.owner,
                    "이 서비스에서 반환하지 않는 오류 타입입니다.",
                ));
            };
            self.variant(variant)?;
            if !seen.insert((owner, case)) {
                return Err(error("E0504", &variant.item, "오류 응답이 중복되었습니다."));
            }
            if http.is_some() != channels.http || grpc.is_some() != channels.grpc {
                return Err(error(
                    "E0504",
                    &variant.item,
                    "오류 상태를 이 타입을 반환하는 모든 프로토콜에 맞게 지정하세요.",
                ));
            }
            let http = http
                .as_ref()
                .map(|n| {
                    n.text
                        .parse::<u16>()
                        .ok()
                        .filter(|v| n.text.len() == 3 && (400..=599).contains(v))
                        .ok_or_else(|| error("E0504", n, "HTTP 오류 상태는 400~599입니다."))
                })
                .transpose()?;
            if let Some(code) = grpc
                && !GRPC_ERRORS.contains(&code.text.as_str())
            {
                return Err(error("E0504", code, "유효한 gRPC 오류 상태가 필요합니다."));
            }
            errors.push(wire::Error {
                owner: owner.into(),
                case: case.into(),
                http,
                grpc: grpc.as_ref().map(|v| v.text.clone()),
            });
        }
        for &owner in used.keys() {
            for case in &self.enums[owner].cases {
                if !seen.contains(&(owner, case.text.as_str())) {
                    return Err(error(
                        "E0504",
                        &service.name,
                        format!("on {owner}.{} 오류 응답을 추가하세요.", case.text),
                    ));
                }
            }
        }
        Ok(errors)
    }
}

#[derive(Default)]
struct Channels {
    http: bool,
    grpc: bool,
}

#[derive(Default)]
struct Paths {
    methods: BTreeSet<(String, String)>,
    templates: BTreeMap<String, String>,
}

impl Paths {
    fn check(&mut self, method: &Name, path: &Name, input: &Record) -> Result<()> {
        let url = path.text.as_str();
        let invalid = || {
            error(
                "E0503",
                path,
                "경로는 /로 시작하며 각 구간에 고정 문자열이나 {필드명}을 씁니다.",
            )
        };
        if !url.starts_with('/') || url.len() > 2048 || matches!(url, "/livez" | "/readyz") {
            return Err(invalid());
        }
        let mut seen = BTreeSet::new();
        let mut shape = String::new();
        if url != "/" {
            for part in url[1..].split('/') {
                shape.push('/');
                if let Some(field) = part.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
                    if !seen.insert(field)
                        || !input
                            .fields
                            .iter()
                            .any(|f| f.name.text == field && f.ty != Type::Bytes)
                    {
                        return Err(error(
                            "E0503",
                            path,
                            format!("'{{{field}}}'에 대응하는 고유한 요청 필드가 필요합니다."),
                        ));
                    }
                    shape.push_str("{}");
                } else if matches!(part, "" | "." | "..")
                    || !part
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-._~".contains(&b))
                {
                    return Err(invalid());
                } else {
                    shape.push_str(part);
                }
            }
        }
        if method.text == "GET" && seen.len() != input.fields.len() {
            return Err(error(
                "E0503",
                path,
                "GET 경로에 요청의 모든 필드를 한 번씩 지정하세요.",
            ));
        }
        if method.text == "POST" && !seen.is_empty() {
            return Err(error(
                "E0503",
                path,
                "현재 POST는 요청 필드를 JSON 본문으로만 받습니다.",
            ));
        }
        if !self.methods.insert((method.text.clone(), shape.clone()))
            || self
                .templates
                .insert(shape, url.into())
                .is_some_and(|other| other != url)
        {
            return Err(error(
                "E0503",
                path,
                "같은 경로에 중복되거나 충돌하는 선언이 있습니다.",
            ));
        }
        Ok(())
    }
}
