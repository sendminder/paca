//! Wire contracts shared by schema emitters and the native service backend.
use crate::ast::Type;

#[derive(Debug, Default)]
pub struct Contract {
    pub package: Option<String>,
    pub messages: Vec<Message>,
    pub services: Vec<Service>,
}

#[derive(Debug)]
pub struct Message {
    pub name: String,
    pub fields: Vec<Field>,
}

#[derive(Debug)]
pub struct Field {
    pub name: String,
    pub ty: Type,
    pub number: u32,
}

#[derive(Debug)]
pub struct Service {
    pub name: String,
    pub methods: Vec<Method>,
    pub errors: Vec<Error>,
}

#[derive(Debug)]
pub struct Method {
    pub transport: Transport,
    pub handler: String,
    pub input: String,
    pub output: String,
    pub error: Option<String>,
}

#[derive(Debug)]
pub enum Transport {
    Http { verb: String, path: String },
    Grpc { rpc: String },
}

#[derive(Debug)]
pub struct Error {
    pub owner: String,
    pub case: String,
    pub http: Option<u16>,
    pub grpc: Option<String>,
}

impl Service {
    pub fn errors_for(&self, method: &Method) -> impl Iterator<Item = &Error> {
        self.errors
            .iter()
            .filter(move |e| Some(&e.owner) == method.error.as_ref())
    }
}

// Code 0 is OK. Error codes 1 through 16 follow gRPC status order.
pub(crate) const GRPC_ERRORS: [&str; 16] = [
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
