//! Optional dispatch measurements. The only route values accepted here have
//! static lifetimes. Neither request bytes nor dynamic path segments enter events.
use crate::Reply;
use hyper::Method;
use serde::Serialize;
use std::{
    env,
    io::{self, Write},
    sync::{
        Mutex,
        mpsc::{self, SyncSender},
    },
    time::Duration,
};
use tokio::{sync::oneshot, time::Instant};

const QUEUE: usize = 256;
pub(crate) const INTERVAL: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Totals {
    http: u64,
    grpc: u64,
    responses: u64,
    errors: u64,
    cancelled: u64,
    busy: u64,
    expired: u64,
    connections_rejected: u64,
    events_dropped: u64,
}

#[derive(Serialize)]
#[serde(
    tag = "event",
    rename_all = "lowercase",
    rename_all_fields = "camelCase"
)]
enum Event {
    Request {
        id: u64,
        protocol: &'static str,
        method: &'static str,
        route: Option<&'static str>,
        outcome: &'static str,
        http_status: Option<u16>,
        grpc_status: Option<u8>,
        elapsed_us: u64,
    },
    Summary {
        shutdown: bool,
        uptime_ms: u64,
        connections: usize,
        active: usize,
        waiting: usize,
        totals: Totals,
    },
}

pub(crate) struct Recorder {
    start: Instant,
    requests: bool,
    totals: Mutex<Totals>,
    output: SyncSender<Event>,
}

fn mode(value: Option<&str>) -> io::Result<Option<bool>> {
    match value {
        None | Some("off") => Ok(None),
        Some("summary") => Ok(Some(false)),
        Some("requests") => Ok(Some(true)),
        _ => Err(io::Error::other(
            "PACA_OBSERVE must be off, summary or requests",
        )),
    }
}

pub(crate) fn open() -> io::Result<Option<(Recorder, oneshot::Receiver<()>)>> {
    let value = env::var_os("PACA_OBSERVE");
    let Some(requests) = mode(value.as_ref().map(|s| s.to_str().unwrap_or("")))? else {
        return Ok(None);
    };
    let (output, events) = mpsc::sync_channel(QUEUE);
    let (done, closed) = oneshot::channel();
    std::thread::Builder::new()
        .name("paca-observe".into())
        .spawn(move || {
            let mut sink = io::stderr();
            let mut line = Vec::with_capacity(512);
            for event in events {
                line.clear();
                if serde_json::to_writer(&mut line, &event).is_err() {
                    break;
                }
                line.push(b'\n');
                if sink.write_all(&line).is_err()
                    || matches!(event, Event::Summary { shutdown: true, .. })
                {
                    break;
                }
            }
            let _ = done.send(());
        })?;
    Ok(Some((
        Recorder {
            start: Instant::now(),
            requests,
            totals: Mutex::default(),
            output,
        },
        closed,
    )))
}

impl Recorder {
    fn emit(&self, event: Event) {
        if self.output.try_send(event).is_err() {
            self.totals.lock().unwrap().events_dropped += 1;
        }
    }

    pub(crate) fn summary(
        &self,
        shutdown: bool,
        connections: usize,
        active: usize,
        waiting: usize,
    ) {
        let totals = *self.totals.lock().unwrap();
        self.emit(Event::Summary {
            shutdown,
            uptime_ms: self.start.elapsed().as_millis() as u64,
            connections,
            active,
            waiting,
            totals,
        });
    }

    pub(crate) fn rejected(&self) {
        self.totals.lock().unwrap().connections_rejected += 1;
    }

    pub(crate) fn begin(&self, started: Instant, grpc: bool, method: &Method) -> Trace<'_> {
        let mut totals = self.totals.lock().unwrap();
        if grpc {
            totals.grpc += 1;
        } else {
            totals.http += 1;
        }
        Trace {
            recorder: Some(self),
            started,
            grpc,
            id: totals.grpc + totals.http,
            method: match *method {
                Method::POST => "POST",
                Method::GET => "GET",
                _ => "OTHER",
            },
            route: None,
            outcome: "response",
        }
    }
}

pub(crate) struct Trace<'a> {
    recorder: Option<&'a Recorder>,
    started: Instant,
    grpc: bool,
    id: u64,
    method: &'static str,
    pub(crate) route: Option<&'static str>,
    pub(crate) outcome: &'static str,
}

impl Trace<'_> {
    pub(crate) fn response(mut self, reply: &Reply) {
        let status = reply.status().as_u16();
        // This measures the server's decision, before transport completion.
        // Unary errors have a trailers-only grpc-status in the initial headers.
        let grpc = if self.grpc && status == 200 {
            Some(
                reply
                    .headers()
                    .get("grpc-status")
                    .map(|v| v.to_str().ok().and_then(|v| v.parse().ok()).unwrap_or(2))
                    .unwrap_or(0),
            )
        } else {
            None
        };
        self.finish(Some(status), grpc);
    }

    fn finish(&mut self, http_status: Option<u16>, grpc_status: Option<u8>) {
        let Some(recorder) = self.recorder.take() else {
            return;
        };
        {
            let mut totals = recorder.totals.lock().unwrap();
            if let Some(status) = http_status {
                totals.responses += 1;
                if status >= 400 || grpc_status.is_some_and(|code| code != 0) {
                    totals.errors += 1;
                }
                match self.outcome {
                    "busy" => totals.busy += 1,
                    "expired" => totals.expired += 1,
                    _ => {}
                }
            } else {
                totals.cancelled += 1;
                self.outcome = "cancelled";
            }
        }
        if recorder.requests {
            recorder.emit(Event::Request {
                id: self.id,
                protocol: if self.grpc { "grpc" } else { "http" },
                method: self.method,
                route: self.route,
                outcome: self.outcome,
                http_status,
                grpc_status,
                elapsed_us: self.started.elapsed().as_micros() as u64,
            });
        }
    }
}

impl Drop for Trace<'_> {
    fn drop(&mut self) {
        // The future may be discarded before it produces any response.
        self.finish(None, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recorder(requests: bool, capacity: usize) -> (Recorder, mpsc::Receiver<Event>) {
        let (output, events) = mpsc::sync_channel(capacity);
        (
            Recorder {
                start: Instant::now(),
                requests,
                totals: Mutex::default(),
                output,
            },
            events,
        )
    }

    #[test]
    fn modes_are_explicit_and_do_not_echo_configuration_values() {
        assert_eq!(mode(None).unwrap(), None);
        assert_eq!(mode(Some("off")).unwrap(), None);
        assert_eq!(mode(Some("summary")).unwrap(), Some(false));
        assert_eq!(mode(Some("requests")).unwrap(), Some(true));
        for input in ["", "token-SECRET", "true"] {
            assert!(
                !mode(Some(input))
                    .unwrap_err()
                    .to_string()
                    .contains("SECRET")
            );
        }
    }

    #[test]
    fn cancellation_and_responses_each_produce_one_event() {
        let (recorder, events) = recorder(true, 3);
        let private = Method::from_bytes(b"CUSTOM").unwrap();
        drop(recorder.begin(Instant::now(), false, &private));
        let mut trace = recorder.begin(Instant::now(), true, &Method::POST);
        trace.outcome = "busy";
        trace.response(&tonic::Status::resource_exhausted("sensitive").into_http());
        recorder.summary(true, 0, 0, 0);
        assert!(matches!(
            events.recv().unwrap(),
            Event::Request {
                id: 1,
                method: "OTHER",
                route: None,
                http_status: None,
                outcome: "cancelled",
                ..
            }
        ));
        let second = events.recv().unwrap();
        assert!(
            !serde_json::to_string(&second)
                .unwrap()
                .contains("sensitive")
        );
        assert!(matches!(
            second,
            Event::Request {
                id: 2,
                http_status: Some(200),
                grpc_status: Some(8),
                outcome: "busy",
                ..
            }
        ));
        let Event::Summary { totals, .. } = events.recv().unwrap() else {
            panic!()
        };
        assert_eq!(
            (totals.http, totals.grpc, totals.responses, totals.cancelled),
            (1, 1, 1, 1)
        );
        assert_eq!(
            (totals.errors, totals.busy, totals.events_dropped),
            (1, 1, 0)
        );
        assert!(events.try_recv().is_err());
    }

    #[test]
    fn full_and_disconnected_queues_do_not_block_measuring_the_next_request() {
        let (recorder, events) = recorder(true, 1);
        for _ in 0..4 {
            drop(recorder.begin(Instant::now(), false, &Method::GET));
        }
        assert_eq!(recorder.totals.lock().unwrap().events_dropped, 3);
        drop(events);
        recorder.summary(true, 0, 0, 0);
        let total = *recorder.totals.lock().unwrap();
        assert_eq!(
            (total.http, total.cancelled, total.events_dropped),
            (4, 4, 4)
        );
    }

    #[test]
    fn summary_only_excludes_request_details() {
        let (recorder, events) = recorder(false, 1);
        let mut trace = recorder.begin(Instant::now(), false, &Method::GET);
        trace.outcome = "expired";
        trace.response(&crate::http::problem(408, "RequestTimeout"));
        recorder.rejected();
        recorder.summary(false, 3, 2, 1);
        let Event::Summary {
            totals,
            connections,
            active,
            waiting,
            ..
        } = events.recv().unwrap()
        else {
            panic!()
        };
        assert_eq!((totals.http, totals.responses, totals.expired), (1, 1, 1));
        assert_eq!(totals.connections_rejected, 1);
        assert_eq!((connections, active, waiting), (3, 2, 1));
    }
}
