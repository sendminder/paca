//! Bound the lifetime of a connection and of the reply buffers it owns.
use crate::Reply;
use hyper::body::{Body, Bytes, Frame, SizeHint};
use std::{
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll},
    time::Duration,
};
use tokio::{
    sync::{Notify, OwnedSemaphorePermit},
    time::{Instant, sleep_until},
};

const IDLE: Duration = Duration::from_secs(30);

struct Deadlines {
    idle: Instant,
    alarm: Instant,
    next_id: u64,
    // At most one per unfinished response. No timer task is spawned per request.
    replies: Vec<(u64, Instant)>,
}

impl Deadlines {
    fn next(&self) -> Instant {
        self.replies
            .iter()
            .fold(self.idle, |at, (_, end)| at.min(*end))
    }
}

pub(crate) struct Connection {
    deadlines: Mutex<Deadlines>,
    earlier: Notify,
    write_limit: Duration,
}

impl Connection {
    pub(crate) fn new(limit: Duration) -> Arc<Self> {
        let first = Instant::now() + limit;
        Arc::new(Self {
            deadlines: Mutex::new(Deadlines {
                idle: first,
                alarm: first,
                next_id: 0,
                replies: Vec::new(),
            }),
            earlier: Notify::new(),
            write_limit: limit,
        })
    }

    pub(crate) fn received(&self) {
        self.deadlines.lock().unwrap().idle = Instant::now() + IDLE;
    }

    pub(crate) async fn expired(&self) {
        loop {
            let alarm = {
                let mut deadlines = self.deadlines.lock().unwrap();
                let next = deadlines.next();
                if next <= Instant::now() {
                    return;
                }
                deadlines.alarm = next;
                next
            };
            tokio::select! {
                _ = sleep_until(alarm) => {},
                _ = self.earlier.notified() => {},
            }
        }
    }

    pub(crate) fn sending(
        self: &Arc<Self>,
        reply: Reply,
        admission: OwnedSemaphorePermit,
        active: OwnedSemaphorePermit,
    ) -> Reply {
        if reply.body().is_end_stream() {
            return reply;
        }
        let id = {
            let mut deadlines = self.deadlines.lock().unwrap();
            let id = deadlines.next_id;
            deadlines.next_id = id.wrapping_add(1);
            let end = Instant::now() + self.write_limit;
            deadlines.replies.push((id, end));
            if end < deadlines.alarm {
                deadlines.alarm = end;
                self.earlier.notify_one();
            }
            id
        };
        let lease = Arc::new(Lease {
            connection: Arc::clone(self),
            id,
            _admission: admission,
            _active: active,
        });
        reply.map(|inner| tonic::body::Body::new(Sending { inner, lease }))
    }
}

// Hyper can drop a response body while still holding its Bytes for a pending
// write. Share the lease with each frame so the last buffer releases the slots.
struct Lease {
    connection: Arc<Connection>,
    id: u64,
    _admission: OwnedSemaphorePermit,
    _active: OwnedSemaphorePermit,
}

impl Drop for Lease {
    fn drop(&mut self) {
        let mut deadlines = self.connection.deadlines.lock().unwrap();
        deadlines.replies.retain(|(id, _)| *id != self.id);
    }
}

struct Chunk {
    bytes: Bytes,
    _lease: Arc<Lease>,
}

impl AsRef<[u8]> for Chunk {
    fn as_ref(&self) -> &[u8] {
        &self.bytes
    }
}

struct Sending {
    inner: tonic::body::Body,
    lease: Arc<Lease>,
}

impl Body for Sending {
    type Data = Bytes;
    type Error = tonic::Status;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Self::Error>>> {
        Pin::new(&mut self.inner).poll_frame(cx).map(|frame| {
            frame.map(|result| {
                result.map(|frame| {
                    frame.map_data(|bytes| {
                        Bytes::from_owner(Chunk {
                            bytes,
                            _lease: Arc::clone(&self.lease),
                        })
                    })
                })
            })
        })
    }

    fn size_hint(&self) -> SizeHint {
        self.inner.size_hint()
    }

    fn is_end_stream(&self) -> bool {
        self.inner.is_end_stream()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use http_body_util::{BodyExt, Full};
    use tokio::{
        sync::Semaphore,
        time::{advance, timeout},
    };

    const LIMIT: Duration = Duration::from_secs(3);

    fn response(c: &Arc<Connection>, permits: &Arc<Semaphore>) -> Reply {
        let body = tonic::body::Body::new(Full::new(Bytes::from_static(b"hello")));
        let permit = || Arc::clone(permits).try_acquire_owned().unwrap();
        c.sending(Reply::new(body), permit(), permit())
    }

    #[tokio::test(start_paused = true)]
    async fn final_frame_slice_controls_both_permits() {
        let c = Connection::new(LIMIT);
        c.received();
        let slots = Arc::new(Semaphore::new(2));
        let mut body = response(&c, &slots).into_body();
        assert_eq!(body.size_hint().exact(), Some(5));
        let bytes = body.frame().await.unwrap().unwrap().into_data().unwrap();
        let tail = bytes.slice(2..);
        drop((bytes, body));
        assert_eq!(tail, "llo");
        assert_eq!(slots.available_permits(), 0);
        assert_eq!(c.deadlines.lock().unwrap().replies.len(), 1);
        drop(tail);
        assert_eq!(slots.available_permits(), 2);
        assert!(c.deadlines.lock().unwrap().replies.is_empty());
        // A cancelled response with no frame polled returns both permits too.
        drop(response(&c, &slots));
        assert_eq!(slots.available_permits(), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn first_header_idle_and_write_limits_are_independent() {
        let started = Instant::now();
        Connection::new(LIMIT).expired().await;
        assert_eq!(started.elapsed(), LIMIT);
        let c = Connection::new(LIMIT);
        c.received();
        let started = Instant::now();
        c.expired().await;
        assert_eq!(started.elapsed(), IDLE);

        let c = Connection::new(LIMIT);
        c.received();
        let slots = Arc::new(Semaphore::new(4));
        let monitor = tokio::spawn({
            let c = Arc::clone(&c);
            async move { c.expired().await }
        });
        tokio::task::yield_now().await;
        advance(LIMIT + Duration::from_secs(1)).await;
        tokio::task::yield_now().await;
        let first = response(&c, &slots);
        advance(Duration::from_secs(1)).await;
        c.received();
        let second = response(&c, &slots);
        drop(first);
        let started = Instant::now();
        timeout(LIMIT + Duration::from_millis(10), monitor)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(started.elapsed(), LIMIT);
        drop(second);
        assert_eq!(slots.available_permits(), 4);
    }

    #[tokio::test(start_paused = true)]
    async fn new_requests_do_not_extend_outstanding_writes() {
        let c = Connection::new(LIMIT);
        c.received();
        let slots = Arc::new(Semaphore::new(2));
        let started = Instant::now();
        let reply = response(&c, &slots);
        advance(Duration::from_secs(2)).await;
        c.received();
        c.expired().await;
        assert_eq!(started.elapsed(), LIMIT);
        drop(reply);
        assert_eq!(slots.available_permits(), 2);
    }
}
