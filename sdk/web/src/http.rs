use crate::{Failure, Handler, IncomingRequest, MAX_BYTES, Reply};
use http_body_util::{BodyExt, Full, Limited};
use hyper::{Method, StatusCode, body::Bytes, header};
use percent_encoding::percent_decode_str;
use serde::{Serialize, de::DeserializeOwned};
use std::str::FromStr;
use tonic::body::Body;

type Endpoint = dyn Fn(&Params, &[u8]) -> Result<Vec<u8>, Failure> + Send + Sync;

pub struct HttpRoute {
    method: Method,
    path: &'static str,
    call: Box<Endpoint>,
}

#[derive(Default)]
pub struct Params(Vec<(&'static str, String)>);

impl Params {
    pub fn get<T: FromStr>(&self, name: &str) -> Result<T, Failure> {
        self.0
            .iter()
            .find(|(k, _)| *k == name)
            .and_then(|(_, v)| v.parse().ok())
            .ok_or_else(Failure::invalid)
    }
}

pub fn get<I: 'static, O: Serialize + 'static>(
    path: &'static str,
    decode: fn(&Params) -> Result<I, Failure>,
    handler: Handler<I, O>,
) -> HttpRoute {
    HttpRoute {
        method: Method::GET,
        path,
        call: Box::new(move |params, _| encode(handler(decode(params)?)?)),
    }
}

pub fn post<I: DeserializeOwned + 'static, O: Serialize + 'static>(
    path: &'static str,
    handler: Handler<I, O>,
) -> HttpRoute {
    HttpRoute {
        method: Method::POST,
        path,
        call: Box::new(move |_, body| {
            let value = serde_json::from_slice(body).map_err(|_| Failure::invalid())?;
            encode(handler(value)?)
        }),
    }
}

fn encode(value: impl Serialize) -> Result<Vec<u8>, Failure> {
    let data = serde_json::to_vec(&value).map_err(|_| Failure::internal())?;
    if data.len() > MAX_BYTES {
        return Err(Failure::internal());
    }
    Ok(data)
}

fn response(status: StatusCode, media: &'static str, body: Vec<u8>) -> Reply {
    hyper::Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, media)
        .header(header::CACHE_CONTROL, "no-store")
        .header("x-content-type-options", "nosniff")
        .body(Body::new(Full::new(Bytes::from(body))))
        .expect("static headers")
}

pub(crate) fn problem(status: u16, code: &str) -> Reply {
    let status = StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    #[derive(Serialize)]
    struct Problem<'a> {
        r#type: &'static str,
        title: &'static str,
        status: u16,
        code: &'a str,
    }
    let data = Problem {
        r#type: "about:blank",
        title: status.canonical_reason().unwrap_or("Error"),
        status: status.as_u16(),
        code,
    };
    response(
        status,
        "application/problem+json",
        serde_json::to_vec(&data).expect("simple scalars"),
    )
}

fn decode_segment(part: &str) -> Result<String, Failure> {
    let bytes = part.as_bytes();
    for (i, c) in bytes.iter().enumerate() {
        if *c == b'%'
            && !bytes
                .get(i + 1..i + 3)
                .is_some_and(|hex| hex.iter().all(u8::is_ascii_hexdigit))
        {
            return Err(Failure::invalid());
        }
    }
    let decoded = percent_decode_str(part)
        .decode_utf8()
        .map_err(|_| Failure::invalid())?;
    if matches!(decoded.as_ref(), "" | "." | "..")
        || decoded.contains(['/', '\\'])
        || decoded.chars().any(char::is_control)
    {
        return Err(Failure::invalid());
    }
    Ok(decoded.into_owned())
}

fn matches_path(template: &'static str, path: &str) -> Result<Option<Params>, Failure> {
    if template.split('/').count() != path.split('/').count() {
        return Ok(None);
    }
    let mut params = Params::default();
    for (segment, part) in template.split('/').zip(path.split('/')) {
        if let Some(name) = segment.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
            params.0.push((name, decode_segment(part)?));
        } else if segment != part {
            return Ok(None);
        }
    }
    Ok(Some(params))
}

async fn read(req: IncomingRequest) -> Result<Bytes, Failure> {
    if req.method() == Method::POST {
        let media = req
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.split(';').next());
        if !media.is_some_and(|v| v.trim().eq_ignore_ascii_case("application/json")) {
            return Err(Failure::new(415, 3, "ExpectedJson"));
        }
    }
    if req.headers().contains_key(header::CONTENT_ENCODING) {
        return Err(Failure::new(415, 3, "UnsupportedEncoding"));
    }
    let body = Limited::new(req.into_body(), MAX_BYTES)
        .collect()
        .await
        .map_err(|e| {
            if e.is::<http_body_util::LengthLimitError>() {
                Failure::new(413, 8, "BodyTooLarge")
            } else {
                Failure::invalid()
            }
        })?;
    Ok(body.to_bytes())
}

pub(crate) async fn dispatch(req: IncomingRequest, routes: &[HttpRoute]) -> Reply {
    let path = req.uri().path();
    if req.method() == Method::GET && matches!(path, "/livez" | "/readyz") {
        return response(
            StatusCode::OK,
            "application/json",
            br#"{"ok":true}"#.to_vec(),
        );
    }
    let mut method_mismatch = false;
    for route in routes {
        let params = match matches_path(route.path, path) {
            Ok(None) => continue,
            Ok(Some(params)) => params,
            Err(_) => return problem(400, "InvalidPath"),
        };
        if route.method != req.method() {
            method_mismatch = true;
            continue;
        }
        let result = read(req).await.and_then(|body| {
            if route.method == Method::GET && !body.is_empty() {
                return Err(Failure::invalid());
            }
            (route.call)(&params, &body)
        });
        return match result {
            Ok(body) => response(StatusCode::OK, "application/json", body),
            Err(err) => problem(err.http, err.code),
        };
    }
    if method_mismatch {
        problem(405, "MethodNotAllowed")
    } else {
        problem(404, "RouteNotFound")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paths_match_whole_segments_and_decode_once() {
        let params = matches_path("/a/{name}/{id}", "/a/%ED%8C%8C%EC%B9%B4/7")
            .unwrap()
            .unwrap();
        assert_eq!(params.get::<i32>("id").unwrap(), 7);
        assert_eq!(params.get::<String>("name").unwrap(), "파카");
        assert!(matches_path("/a/{id}", "/a/7/more").unwrap().is_none());
        for bad in ["", "%", "%ff", "%2F", "%00", "%2e%2e", "a%5Cb", "%2x"] {
            assert!(decode_segment(bad).is_err(), "{bad}");
        }
        assert_eq!(decode_segment("%252e").unwrap(), "%2e");
    }
}
