//! Schema generation has no access to the filesystem or the Rust backend.
mod json;
mod openapi;
use crate::{
    Program,
    ast::Type,
    contract::Transport,
    diagnostic::{Diagnostic, Result, Span},
};
use std::fmt::Write;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Schema {
    Proto,
    OpenApi,
}

impl Program {
    pub fn schema(&self, kind: Schema) -> Result<String> {
        match kind {
            Schema::Proto => self.proto(),
            Schema::OpenApi => self.openapi(),
        }
    }

    fn proto(&self) -> Result<String> {
        if self.contract.messages.is_empty() {
            return Err(Diagnostic::new(
                "E0505",
                Span::default(),
                "Protobuf 스키마에는 message 선언이 필요합니다.",
            ));
        }
        let mut text = String::from("syntax = \"proto3\";\n");
        if let Some(package) = &self.contract.package {
            writeln!(text, "package {package};").unwrap();
        }
        for message in &self.contract.messages {
            writeln!(text, "\nmessage {} {{", message.name).unwrap();
            for field in &message.fields {
                let ty = match field.ty {
                    Type::I32 => "int32",
                    Type::I64 => "int64",
                    Type::Bool => "bool",
                    Type::Text => "string",
                    Type::Bytes => "bytes",
                    _ => unreachable!("non-wire type in checked contract"),
                };
                writeln!(text, "  {ty} {} = {};", field.name, field.number).unwrap();
            }
            text.push_str("}\n");
        }
        for service in &self.contract.services {
            let mut started = false;
            for method in &service.methods {
                if let Transport::Grpc { rpc } = &method.transport {
                    if !started {
                        writeln!(text, "\nservice {} {{", service.name).unwrap();
                        started = true;
                    }
                    writeln!(
                        text,
                        "  rpc {rpc} ({}) returns ({});",
                        method.input, method.output
                    )
                    .unwrap();
                }
            }
            if started {
                text.push_str("}\n");
            }
        }
        Ok(text)
    }
}
