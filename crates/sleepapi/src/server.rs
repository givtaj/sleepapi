use crate::{Channel, Request, Sim};
use http_body_util::{BodyExt, Full};
use hyper::body::{Bytes, Incoming};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::net::TcpListener;
use tokio::task::{JoinHandle, JoinSet};

/// A local HTTP server on `127.0.0.1` and a free port. Every request is
/// captured in [`Sim::request`] and answered from that channel's script.
/// A [`Reply::lost`](crate::Reply::lost) closes the connection without a reply.
/// The server stops when this value is dropped: open connections close, and
/// no request after that is captured or answered.
#[derive(Debug)]
pub struct Server {
    addr: SocketAddr,
    stopped: Arc<AtomicBool>,
    task: JoinHandle<()>,
}

impl Server {
    /// The base URL, such as `http://127.0.0.1:49152`, without a trailing slash.
    pub fn url(&self) -> String {
        format!("http://{}", self.addr)
    }
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        // The abort closes the connections, but the runtime does that a
        // moment later. The flag counts at once.
        self.stopped.store(true, Ordering::SeqCst);
        self.task.abort();
    }
}

impl Sim {
    /// Starts a local HTTP server for code that makes real HTTP calls.
    /// Point the client's base URL (Slack webhook URL, SDK endpoint) at
    /// [`Server::url`]. Must be called inside a Tokio runtime.
    pub async fn serve(&self) -> std::io::Result<Server> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
        let addr = listener.local_addr()?;
        let channel = self.request();
        let stopped = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stopped);
        let task = tokio::spawn(async move {
            // The connections end with this task.
            let mut connections = JoinSet::new();
            while let Ok((stream, _)) = listener.accept().await {
                let (channel, flag) = (channel.clone(), Arc::clone(&flag));
                connections.spawn(async move {
                    let service =
                        service_fn(move |req| handle(channel.clone(), Arc::clone(&flag), req));
                    let _ = http1::Builder::new()
                        .serve_connection(TokioIo::new(stream), service)
                        .await;
                });
            }
            // After a failed accept, the open connections still get their replies.
            while connections.join_next().await.is_some() {}
        });
        Ok(Server {
            addr,
            stopped,
            task,
        })
    }
}

type BoxError = Box<dyn std::error::Error + Send + Sync>;

async fn handle(
    channel: Channel<Request>,
    stopped: Arc<AtomicBool>,
    req: hyper::Request<Incoming>,
) -> Result<hyper::Response<Full<Bytes>>, BoxError> {
    let request = capture(req).await?;
    // An error makes hyper close the connection unanswered.
    if stopped.load(Ordering::SeqCst) {
        return Err("the server was dropped".into());
    }
    let reply = channel.send(request).await?;
    let mut response = hyper::Response::builder().status(reply.status);
    for (name, value) in &reply.headers {
        response = response.header(name, value);
    }
    Ok(response.body(Full::new(Bytes::from(reply.body)))?)
}

async fn capture(req: hyper::Request<Incoming>) -> Result<Request, BoxError> {
    let (parts, body) = req.into_parts();
    let body = body.collect().await?.to_bytes();
    let url = parts
        .uri
        .path_and_query()
        .map_or_else(|| parts.uri.path().to_owned(), |p| p.as_str().to_owned());
    let mut request =
        Request::new(parts.method.as_str(), url).body(String::from_utf8_lossy(&body).into_owned());
    if std::str::from_utf8(&body).is_err() {
        request.binary = Some(body.into());
    }
    for name in parts.headers.keys() {
        let values: Vec<_> = parts
            .headers
            .get_all(name)
            .iter()
            .map(|value| String::from_utf8_lossy(value.as_bytes()))
            .collect();
        request = request.header(name.as_str(), values.join(", "));
    }
    Ok(request)
}
