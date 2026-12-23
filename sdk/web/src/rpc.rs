//! Unary gRPC transport. Tonic owns the codec, metadata and final status encoding.
use crate::{Handler, IncomingRequest, MAX_BYTES, Reply};
use http_body_util::{BodyExt, Full, Limited};
use hyper::{Method, StatusCode, header};
use prost::Message;
use std::{
    future::{Ready, ready},
    pin::Pin,
    time::Duration,
};
use tonic::{
    Code, Request, Response, Status,
    server::{Grpc, UnaryService},
};
use tonic_prost::ProstCodec;

type ResponseFuture = Pin<Box<dyn Future<Output = Reply> + Send>>;

pub struct RpcRoute {
    path: &'static str,
    call: Box<dyn Fn(IncomingRequest) -> ResponseFuture + Send + Sync>,
}

struct Unary<I, O>(Handler<I, O>);

impl<I, O: Message> UnaryService<I> for Unary<I, O> {
    type Response = O;
    type Future = Ready<Result<Response<O>, Status>>;

    fn call(&mut self, request: Request<I>) -> Self::Future {
        ready(
            (self.0)(request.into_inner())
                .map_err(|err| Status::new(Code::from_i32(err.grpc), err.code))
                .and_then(|out| {
                    if out.encoded_len() > MAX_BYTES {
                        Err(Status::resource_exhausted("MessageTooLarge"))
                    } else {
                        Ok(Response::new(out))
                    }
                }),
        )
    }
}

pub fn unary<I, O>(path: &'static str, handler: Handler<I, O>) -> RpcRoute
where
    I: Message + Default + Send + Sync + 'static,
    O: Message + Send + Sync + 'static,
{
    RpcRoute {
        path,
        call: Box::new(move |req| Box::pin(process(req, handler))),
    }
}

async fn process<I, O>(req: IncomingRequest, handler: Handler<I, O>) -> Reply
where
    I: Message + Default + Send + Sync + 'static,
    O: Message + Send + Sync + 'static,
{
    let (parts, body) = req.into_parts();
    // Bound total bytes as well as the decoded message, including the five-byte gRPC envelope.
    let data = match Limited::new(body, MAX_BYTES + 5).collect().await {
        Ok(buf) => buf.to_bytes(),
        Err(e) if e.is::<http_body_util::LengthLimitError>() => {
            return Status::resource_exhausted("MessageTooLarge").into_http();
        }
        Err(_) => return Status::cancelled("Cancelled").into_http(),
    };
    if let Err(status) = check_envelope(&data) {
        return status.into_http();
    }
    let mut codec = Grpc::new(ProstCodec::<O, I>::new())
        .max_decoding_message_size(MAX_BYTES)
        .max_encoding_message_size(MAX_BYTES);
    codec
        .unary(
            Unary(handler),
            hyper::Request::from_parts(parts, Full::new(data)),
        )
        .await
}

fn check_envelope(data: &[u8]) -> Result<(), Status> {
    let [flag, a, b, c, d, body @ ..] = data else {
        return Err(Status::invalid_argument("MissingMessage"));
    };
    let size = u32::from_be_bytes([*a, *b, *c, *d]) as usize;
    if *flag != 0 {
        return Err(Status::unimplemented("CompressionDisabled"));
    }
    if size > MAX_BYTES {
        return Err(Status::resource_exhausted("MessageTooLarge"));
    }
    if size != body.len() {
        return Err(Status::invalid_argument("ExpectedUnaryMessage"));
    }
    Ok(())
}

pub(crate) async fn dispatch(
    req: IncomingRequest,
    routes: &[RpcRoute],
    trace: &mut Option<crate::observe::Trace<'_>>,
) -> Reply {
    let media = req
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(';').next());
    if !matches!(media, Some("application/grpc" | "application/grpc+proto")) {
        return hyper::Response::builder()
            .status(StatusCode::UNSUPPORTED_MEDIA_TYPE)
            .body(tonic::body::Body::empty())
            .unwrap();
    }
    if req.method() == Method::POST
        && let Some(route) = routes.iter().find(|r| r.path == req.uri().path())
    {
        if let Some(trace) = trace {
            trace.route = Some(route.path);
        }
        return (route.call)(req).await;
    }
    Status::unimplemented("UnknownMethod").into_http()
}

pub(crate) fn timeout(value: &[u8]) -> Option<Duration> {
    let (&unit, digits) = value.split_last()?;
    if !(1..=8).contains(&digits.len()) || !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let n = std::str::from_utf8(digits).ok()?.parse::<u64>().ok()?;
    Some(match unit {
        b'H' => Duration::from_secs(n * 3600),
        b'M' => Duration::from_secs(n * 60),
        b'S' => Duration::from_secs(n),
        b'm' => Duration::from_millis(n),
        b'u' => Duration::from_micros(n),
        b'n' => Duration::from_nanos(n),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deadline_units_are_case_sensitive() {
        assert_eq!(timeout(b"5M"), Some(Duration::from_secs(300)));
        assert_eq!(timeout(b"5m"), Some(Duration::from_millis(5)));
        assert_eq!(timeout(b"5000u"), timeout(b"5m"));
        assert_eq!(timeout(b"00000001H"), timeout(b"3600S"));
        assert_eq!(timeout(b"1n"), Some(Duration::from_nanos(1)));
        for bad in ["", "S", "123456789m", "2h", "-5m", "1.5S", "3s"] {
            assert!(timeout(bad.as_bytes()).is_none());
        }
    }

    #[test]
    fn unary_requires_exactly_one_bounded_uncompressed_message() {
        check_envelope(&[0, 0, 0, 0, 0]).unwrap();
        assert_eq!(
            check_envelope(&[0, 0, 16, 0, 1]).unwrap_err().code(),
            Code::ResourceExhausted
        );
        assert_eq!(
            check_envelope(&[1, 0, 0, 0, 0]).unwrap_err().code(),
            Code::Unimplemented
        );
        for data in [&[][..], &[0, 0, 0, 0, 1], &[0, 0, 0, 0, 0, 0, 0, 0, 0, 0]] {
            assert_eq!(
                check_envelope(data).unwrap_err().code(),
                Code::InvalidArgument
            );
        }
    }
}
