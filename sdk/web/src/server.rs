use crate::connection::Connection;
use crate::observe::{self, Recorder, Trace};
use crate::{HttpRoute, IncomingRequest, MAX_HEADERS, Reply, RpcRoute, http, rpc};
use hyper::{
    server::conn::{http1, http2},
    service::service_fn,
};
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use std::{
    convert::Infallible, env, io, net::Ipv4Addr, process::ExitCode, sync::Arc, time::Duration,
};
use tokio::{
    net::{TcpListener, TcpStream},
    sync::{Semaphore, watch},
    task::JoinSet,
    time::{Instant, timeout, timeout_at},
};
use tonic::Status;

const ACTIVE: usize = 128;
const WAITING: usize = 64;
const CONNECTIONS: usize = 256;
const TIMEOUT: Duration = Duration::from_secs(3);
const GRACE: Duration = Duration::from_secs(10);

struct Server {
    http: Vec<HttpRoute>,
    grpc: Vec<RpcRoute>,
    admitted: Arc<Semaphore>,
    active: Arc<Semaphore>,
    draining: watch::Sender<bool>,
    observe: Option<Recorder>,
}

impl Server {
    async fn handle(
        &self,
        req: IncomingRequest,
        grpc: bool,
        connection: &Arc<Connection>,
    ) -> Reply {
        let started = Instant::now();
        connection.received();
        let mut trace = self
            .observe
            .as_ref()
            .map(|recorder| recorder.begin(started, grpc, req.method()));
        let response = self
            .dispatch(req, grpc, connection, started, &mut trace)
            .await;
        if let Some(trace) = trace {
            trace.response(&response);
        }
        response
    }

    fn summary(&self, shutdown: bool, connections: usize) {
        if let Some(recorder) = &self.observe {
            let active = ACTIVE - self.active.available_permits();
            let admitted = ACTIVE + WAITING - self.admitted.available_permits();
            recorder.summary(
                shutdown,
                connections,
                active,
                admitted.saturating_sub(active),
            );
        }
    }

    async fn dispatch(
        &self,
        req: IncomingRequest,
        grpc: bool,
        connection: &Arc<Connection>,
        started: Instant,
        trace: &mut Option<Trace<'_>>,
    ) -> Reply {
        let busy = |trace: &mut Option<Trace<'_>>| {
            if let Some(trace) = trace {
                trace.outcome = "busy";
            }
            if grpc {
                Status::resource_exhausted("Busy").into_http()
            } else {
                http::problem(503, "Busy")
            }
        };
        let expired = |trace: &mut Option<Trace<'_>>| {
            if let Some(trace) = trace {
                trace.outcome = "expired";
            }
            if grpc {
                Status::deadline_exceeded("DeadlineExceeded").into_http()
            } else {
                http::problem(408, "RequestTimeout")
            }
        };
        let headers = req
            .headers()
            .iter()
            .map(|(k, v)| k.as_str().len() + v.as_bytes().len() + 4)
            .sum::<usize>();
        if headers > MAX_HEADERS {
            return if grpc {
                Status::resource_exhausted("HeadersTooLarge").into_http()
            } else {
                http::problem(431, "HeadersTooLarge")
            };
        }
        // A saturated handler pool must not prevent liveness checks.
        let draining = *self.draining.borrow();
        if !grpc
            && req.method() == hyper::Method::GET
            && let Some(reply) = http::health(
                req.uri().path(),
                !draining && self.admitted.available_permits() > 0,
            )
        {
            if let Some(trace) = trace {
                trace.route = Some(if req.uri().path() == "/livez" {
                    "/livez"
                } else {
                    "/readyz"
                });
            }
            return reply;
        }
        if draining {
            return busy(trace);
        }
        let budget = if grpc && let Some(header) = req.headers().get("grpc-timeout") {
            let Some(requested) = rpc::timeout(header.as_bytes()) else {
                return Status::invalid_argument("InvalidTimeout").into_http();
            };
            TIMEOUT.min(requested)
        } else {
            TIMEOUT
        };
        let deadline = started + budget;
        if Instant::now() >= deadline {
            return expired(trace);
        }
        let Ok(admission) = Arc::clone(&self.admitted).try_acquire_owned() else {
            return busy(trace);
        };
        let work = async {
            let Ok(active) = Arc::clone(&self.active).acquire_owned().await else {
                return busy(trace);
            };
            if Instant::now() >= deadline {
                return expired(trace);
            }
            let reply = if grpc {
                rpc::dispatch(req, &self.grpc, trace).await
            } else {
                http::dispatch(req, &self.http, trace).await
            };
            connection.sending(reply, admission, active)
        };
        let response = timeout_at(deadline, work).await;
        match response {
            Ok(reply) if Instant::now() < deadline => reply,
            _ => expired(trace),
        }
    }

    async fn connection(self: Arc<Self>, stream: TcpStream, grpc: bool) {
        let mut shutdown = self.draining.subscribe();
        if *shutdown.borrow() {
            return;
        }
        let _ = stream.set_nodelay(true);
        let io = TokioIo::new(stream);
        let connection = Connection::new(TIMEOUT);
        let limits = Arc::clone(&connection);
        let service = service_fn(move |request| {
            let server = Arc::clone(&self);
            let connection = Arc::clone(&connection);
            async move { Ok::<_, Infallible>(server.handle(request, grpc, &connection).await) }
        });
        if grpc {
            let mut builder = http2::Builder::new(TokioExecutor::new());
            builder
                .timer(TokioTimer::new())
                .max_concurrent_streams(64_u32)
                .max_header_list_size(MAX_HEADERS as u32)
                .max_send_buf_size(64 * 1024)
                .keep_alive_interval(Duration::from_secs(30))
                .keep_alive_timeout(TIMEOUT);
            let conn = builder.serve_connection(io, service);
            tokio::pin!(conn);
            tokio::select! {
                _=&mut conn=>{},
                _=limits.expired()=>{},
                _=shutdown.changed()=>{ conn.as_mut().graceful_shutdown(); let _=conn.await; }
            }
        } else {
            let mut builder = http1::Builder::new();
            builder
                .timer(TokioTimer::new())
                .header_read_timeout(TIMEOUT)
                .max_buf_size(MAX_HEADERS);
            let conn = builder.serve_connection(io, service);
            tokio::pin!(conn);
            tokio::select! {
                _=&mut conn=>{},
                _=limits.expired()=>{},
                _=shutdown.changed()=>{ conn.as_mut().graceful_shutdown(); let _=conn.await; }
            }
        }
    }
}

fn port(var: &str, default: u16) -> io::Result<u16> {
    match env::var(var) {
        Ok(text) => text
            .parse::<u16>()
            .map_err(|_| io::Error::other(format!("{var} must be a port number"))),
        Err(env::VarError::NotPresent) => Ok(default),
        Err(_) => Err(io::Error::other(format!("invalid {var}"))),
    }
}

async fn bind(enabled: bool, key: &str, default: u16) -> io::Result<Option<TcpListener>> {
    if enabled {
        Ok(Some(
            TcpListener::bind((Ipv4Addr::LOCALHOST, port(key, default)?)).await?,
        ))
    } else {
        Ok(None)
    }
}

async fn accept(socket: &Option<TcpListener>) -> io::Result<TcpStream> {
    match socket {
        Some(listener) => listener.accept().await.map(|(stream, _)| stream),
        None => std::future::pending().await,
    }
}

#[cfg(unix)]
fn stop_signal() -> io::Result<impl Future<Output = io::Result<()>>> {
    use tokio::signal::unix::{SignalKind, signal};
    // Register before publishing listener addresses. An async fn would do
    // this only when polled, racing supervisors that stop a newly ready app.
    let mut term = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    Ok(async move {
        tokio::select! { _=term.recv()=>{}, _=interrupt.recv()=>{} }
        Ok(())
    })
}

#[cfg(not(unix))]
fn stop_signal() -> io::Result<impl Future<Output = io::Result<()>>> {
    Ok(tokio::signal::ctrl_c())
}

async fn listen(http: Vec<HttpRoute>, grpc: Vec<RpcRoute>) -> io::Result<()> {
    let http_socket = bind(!http.is_empty(), "PACA_HTTP_PORT", 8080).await?;
    let grpc_socket = bind(!grpc.is_empty(), "PACA_GRPC_PORT", 9090).await?;
    let (observe, flushed) = observe::open()?.unzip();
    let server = Arc::new(Server {
        observe,
        http,
        grpc,
        admitted: Arc::new(Semaphore::new(ACTIVE + WAITING)),
        active: Arc::new(Semaphore::new(ACTIVE)),
        draining: watch::channel(false).0,
    });
    let mut tasks = JoinSet::new();
    let mut snapshots =
        tokio::time::interval_at(Instant::now() + observe::INTERVAL, observe::INTERVAL);
    snapshots.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let stop = stop_signal()?;
    tokio::pin!(stop);
    for (name, socket) in [("HTTP", &http_socket), ("gRPC", &grpc_socket)] {
        if let Some(listener) = socket {
            eprintln!("Paca {name} listening on {}", listener.local_addr()?);
        }
    }
    loop {
        let (stream, grpc) = tokio::select! {
            biased;
            result=&mut stop=>{result?;break;}
            _=snapshots.tick(),if server.observe.is_some()=>{server.summary(false, tasks.len());continue;}
            _=tasks.join_next(),if !tasks.is_empty()=>continue,
            result=accept(&http_socket)=> (result,false),
            result=accept(&grpc_socket)=> (result,true),
        };
        let stream = match stream {
            Ok(stream) => stream,
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::Interrupted
                        | io::ErrorKind::ConnectionAborted
                        | io::ErrorKind::ConnectionReset
                ) =>
            {
                continue;
            }
            Err(e) => return Err(e),
        };
        if tasks.len() >= CONNECTIONS {
            if let Some(recorder) = &server.observe {
                recorder.rejected();
            }
            continue;
        }
        tasks.spawn(Arc::clone(&server).connection(stream, grpc));
    }
    drop((http_socket, grpc_socket));
    server.draining.send_replace(true);
    if timeout(GRACE, async { while tasks.join_next().await.is_some() {} })
        .await
        .is_err()
    {
        tasks.shutdown().await;
    }
    if let Some(flushed) = flushed {
        server.summary(true, 0);
        let _ = timeout(Duration::from_millis(250), flushed).await;
    }
    Ok(())
}

pub fn serve(http: Vec<HttpRoute>, grpc: Vec<RpcRoute>) -> ExitCode {
    let workers = std::thread::available_parallelism()
        .map_or(2, usize::from)
        .clamp(2, 8);
    let result = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(workers)
        .enable_all()
        .build()
        .and_then(|rt| rt.block_on(listen(http, grpc)));
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Paca server: {e}");
            ExitCode::FAILURE
        }
    }
}
