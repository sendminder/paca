//! Bind each checked endpoint to its Paca function. The SDK handles transport details.
use super::*;
use crate::contract::{GRPC_ERRORS, Method, Service, Transport};

impl Program {
    pub(super) fn wire_structs(&self, code: &mut String) {
        for message in &self.contract.messages {
            code.push_str(r#"#[derive(Clone, PartialEq, Eq, paca_web::prost::Message, paca_web::serde::Deserialize, paca_web::serde::Serialize)]
#[prost(prost_path = "paca_web::prost")]
#[serde(crate = "paca_web::serde", deny_unknown_fields)]
"#);
            writeln!(code, "struct T_{} {{", message.name).unwrap();
            for field in &message.fields {
                let (wire, adapter) = match field.ty {
                    Type::I32 => ("int32", None),
                    Type::I64 => ("int64", Some("decimal")),
                    Type::Bool => ("bool", None),
                    Type::Text => ("string", None),
                    Type::Bytes => ("bytes=\"vec\"", Some("bytes")),
                    _ => unreachable!("unsupported wire type"),
                };
                writeln!(code, "#[prost({wire},tag=\"{}\")]", field.number).unwrap();
                writeln!(code, "#[serde(rename={:?})]", field.name).unwrap();
                if let Some(module) = adapter {
                    writeln!(code, "#[serde(with=\"paca_web::wire::{module}\")]").unwrap();
                }
                writeln!(code, "p_{}: {},", field.name, field.ty.rust()).unwrap();
            }
            code.push_str("}\n");
        }
    }

    pub(super) fn server_main(&self) -> String {
        let mut code = String::from(
            r#"fn main() -> std::process::ExitCode {
#[cfg(paca_temporary_service)]
{
    fn release_scratch() -> std::io::Result<()> {
        let exe = std::env::current_exe()?;
        let dir = exe.parent().ok_or_else(|| std::io::Error::other("missing run directory"))?;
        let name = env!("PACA_SCRATCH_NAME");
        if !name.starts_with(&format!(".paca-build-{}-", std::process::id()))
            || dir.file_name() != Some(std::ffi::OsStr::new(name))
            || exe.file_name() != Some(std::ffi::OsStr::new("program")) {
            return Err(std::io::Error::other("unexpected run directory"));
        }
        std::fs::remove_file(&exe)?;
        std::fs::remove_dir(dir)
    }
    if let Err(e) = release_scratch() {
        eprintln!("Paca run: {e}");
        return std::process::ExitCode::FAILURE;
    }
}
let mut http=Vec::new();
let mut rpc=Vec::new();
"#,
        );
        let package = self
            .contract
            .package
            .as_ref()
            .map_or_else(String::new, |name| format!("{name}."));
        for service in &self.contract.services {
            for method in &service.methods {
                let handler = wrapper(service, method);
                match &method.transport {
                    Transport::Grpc { rpc } => {
                        let path = format!("/{package}{}/{rpc}", service.name);
                        writeln!(code, "rpc.push(paca_web::unary({path:?},{handler}));").unwrap();
                    }
                    Transport::Http { verb, path } if verb == "POST" => {
                        writeln!(code, "http.push(paca_web::post({path:?},{handler}));").unwrap();
                    }
                    Transport::Http { path, .. } => {
                        let input = self
                            .contract
                            .messages
                            .iter()
                            .find(|m| m.name == method.input)
                            .unwrap();
                        writeln!(
                            code,
                            "http.push(paca_web::get({path:?}, |params| Ok(T_{} {{",
                            input.name
                        )
                        .unwrap();
                        for field in &input.fields {
                            writeln!(code, "p_{}: params.get({:?})?,", field.name, field.name)
                                .unwrap();
                        }
                        writeln!(code, "}}),{handler}));").unwrap();
                    }
                }
            }
        }
        code.push_str("paca_web::serve(http,rpc)\n}\n");
        code
    }
}

fn wrapper(service: &Service, method: &Method) -> String {
    let call = format!("f_{}(value)", method.handler);
    let Some(owner) = &method.error else {
        return format!("|value| Ok({call})");
    };
    let mut out = format!("|value| {call}.map_err(|err| match err {{\n");
    for error in service.errors_for(method) {
        let http = error.http.unwrap_or(500);
        let grpc = error
            .grpc
            .as_ref()
            .map_or(13, |v| 1 + GRPC_ERRORS.iter().position(|x| x == v).unwrap());
        writeln!(
            out,
            "T_{owner}::V_{} => paca_web::Failure::new({http},{grpc},{:?}),",
            error.case, error.case
        )
        .unwrap();
    }
    out.push_str("})");
    out
}
