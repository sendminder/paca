//! Loopback-only development runtime. No network access occurs before serve().
#![forbid(unsafe_code)]

mod connection;
mod http;
mod observe;
mod rpc;
mod server;
pub mod wire;

pub use {
    http::{HttpRoute, Params, get, post},
    prost,
    rpc::{RpcRoute, unary},
    serde,
    server::serve,
};

use hyper::{Request, Response, body::Incoming};
use tonic::body::Body;

type IncomingRequest = Request<Incoming>;
type Reply = Response<Body>;
type Handler<I, O> = fn(I) -> Result<O, Failure>;
const MAX_BYTES: usize = 1024 * 1024;
const MAX_HEADERS: usize = 16 * 1024;

#[derive(Clone, Copy, Debug)]
pub struct Failure {
    http: u16,
    grpc: i32,
    code: &'static str,
}

impl Failure {
    pub fn new(http: u16, grpc: i32, code: &'static str) -> Self {
        Self { http, grpc, code }
    }
    fn invalid() -> Self {
        Self::new(400, 3, "InvalidRequest")
    }
    fn internal() -> Self {
        Self::new(500, 13, "Internal")
    }
}
