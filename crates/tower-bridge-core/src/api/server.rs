//! HTTP server lifecycle: runs on its own thread with a Tokio runtime and
//! stops gracefully, so it can be restarted when settings change.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use std::pin::Pin;
use std::task::{Context, Poll};

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::net::TcpStream;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc, watch};
use tokio_rustls::TlsAcceptor;
use tracing::{debug, info, warn};

use super::ApiBackend;
use super::mcp::McpServer;
use super::rest::{Ctx, MAX_READ_STREAMS, MAX_STREAMS, router};
use super::tls::Identity;

pub struct ApiServer {
    addr: SocketAddr,
    shutdown: Option<watch::Sender<bool>>,
    join: Option<JoinHandle<()>>,
}

impl ApiServer {
    /// Bind `addr` and start serving, with HTTPS when `tls` is given (plain
    /// HTTP then only from loopback). Bind errors are returned immediately.
    pub fn start(
        addr: SocketAddr,
        backend: Arc<dyn ApiBackend>,
        tls: Option<Identity>,
    ) -> std::io::Result<Self> {
        let listener = std::net::TcpListener::bind(addr)?;
        listener.set_nonblocking(true)?;
        let local = listener.local_addr()?;
        let (tx, mut rx) = watch::channel(false);
        let ctx = Ctx {
            mcp: Arc::new(McpServer::new(backend.clone())),
            backend,
            lan: !local.ip().is_loopback(),
            streams: Arc::new(Semaphore::new(MAX_STREAMS)),
            read_streams: Arc::new(Semaphore::new(MAX_READ_STREAMS)),
            read_peers: Arc::default(),
            stopping: rx.clone(),
        };
        let app = router(ctx);
        let listening = match &tls {
            Some(tls) => format!("https://{local} (certificate SHA-256 {})", tls.fingerprint),
            None => format!("http://{local}"),
        };
        let join = std::thread::Builder::new()
            .name("api-server".into())
            .spawn(move || {
                let runtime = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(rt) => rt,
                    Err(e) => {
                        warn!("API server runtime failed: {e}");
                        return;
                    }
                };
                runtime.block_on(async move {
                    let listener = match tokio::net::TcpListener::from_std(listener) {
                        Ok(listener) => Guarded {
                            tcp: Tcp {
                                listener,
                                slots: Arc::new(Semaphore::new(MAX_CONNECTIONS)),
                                peers: Arc::default(),
                            },
                            tls: tls.map(|tls| {
                                let (ready_tx, ready_rx) = mpsc::unbounded_channel();
                                Tls {
                                    acceptor: TlsAcceptor::from(tls.config),
                                    ready_tx,
                                    ready_rx,
                                }
                            }),
                        },
                        Err(e) => {
                            warn!("API server listener failed: {e}");
                            return;
                        }
                    };
                    let shutdown = async move {
                        let _ = rx.wait_for(|s| *s).await;
                    };
                    if let Err(e) = axum::serve(
                        listener,
                        app.into_make_service_with_connect_info::<PeerAddr>(),
                    )
                    .with_graceful_shutdown(shutdown)
                    .await
                    {
                        warn!("API server stopped: {e}");
                    }
                });
            })?;
        info!("API server listening on {listening}");
        Ok(Self {
            addr: local,
            shutdown: Some(tx),
            join: Some(join),
        })
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.addr
    }

    /// Stop accepting connections and wait (bounded) for the thread to end.
    pub fn stop(&mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(true);
        }
        if let Some(join) = self.join.take() {
            let deadline = Instant::now() + Duration::from_secs(2);
            while !join.is_finished() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(10));
            }
            if join.is_finished() {
                let _ = join.join();
            }
            info!("API server on {} stopped", self.addr);
        }
    }
}

impl Drop for ApiServer {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Connections served at once; more wait in the kernel's backlog instead of
/// taking file descriptors the rest of the app needs (the database, the
/// bridge, MQTT).
const MAX_CONNECTIONS: usize = 64;
/// Connections one address on the network may hold, so that a single host
/// cannot take every slot before it even sent a token. Loopback clients are
/// not limited: a local program can do worse than that anyway.
const MAX_PER_PEER: usize = 16;
/// A connection is closed when it was this long without an answer: idle
/// after its last response, or a request that has not been answered this
/// long after its first byte arrived. More bytes of the same request do not
/// extend it, so headers trickling in a byte at a time cannot hold a slot
/// for ever. Hyper keeps reading while a request is answered, so this must be
/// longer than any answer takes.
const IDLE_TIMEOUT: Duration = Duration::from_secs(if cfg!(test) { 3 } else { 30 });

/// The listener with a cap on connections, in all and per address, and a
/// timeout on each.
struct Guarded {
    tcp: Tcp,
    tls: Option<Tls>,
}

struct Tcp {
    listener: tokio::net::TcpListener,
    slots: Arc<Semaphore>,
    peers: Arc<Mutex<HashMap<IpAddr, usize>>>,
}

struct Tls {
    acceptor: TlsAcceptor,
    ready_tx: mpsc::UnboundedSender<(GuardedStream, SocketAddr)>,
    ready_rx: mpsc::UnboundedReceiver<(GuardedStream, SocketAddr)>,
}

impl Tcp {
    async fn accept(&self) -> (TcpStream, SocketAddr, OwnedSemaphorePermit, PeerSlot) {
        loop {
            let Ok(permit) = self.slots.clone().acquire_owned().await else {
                // Never closed; wait as for a failed accept.
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            };
            loop {
                match self.listener.accept().await {
                    Ok((stream, addr)) => {
                        let Some(peer) = PeerSlot::take(&self.peers, addr.ip(), MAX_PER_PEER)
                        else {
                            // Over its share: closed at once, the slot stays free.
                            debug!("API server: too many connections from {}", addr.ip());
                            continue;
                        };
                        return (stream, addr, permit, peer);
                    }
                    Err(e) => {
                        // Out of file descriptors and the like: wait, retry.
                        debug!("API server accept failed: {e}");
                        tokio::time::sleep(Duration::from_millis(100)).await;
                    }
                }
            }
        }
    }
}

impl axum::serve::Listener for Guarded {
    type Io = GuardedStream;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        let Some(tls) = &mut self.tls else {
            let (stream, addr, permit, peer) = self.tcp.accept().await;
            return (GuardedStream::new(Box::new(stream), permit, peer), addr);
        };
        loop {
            // A slow handshake must not hold up the next connection.
            tokio::select! {
                (stream, addr, permit, peer) = self.tcp.accept() => {
                    let acceptor = tls.acceptor.clone();
                    let ready = tls.ready_tx.clone();
                    tokio::spawn(async move {
                        let secured = secure(stream, addr, acceptor);
                        if let Ok(Some(io)) = tokio::time::timeout(IDLE_TIMEOUT, secured).await {
                            let _ = ready.send((GuardedStream::new(io, permit, peer), addr));
                        }
                    });
                }
                Some(ready) = tls.ready_rx.recv() => return ready,
            }
        }
    }

    fn local_addr(&self) -> std::io::Result<Self::Addr> {
        self.tcp.listener.local_addr()
    }
}

trait Io: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}

async fn secure(
    mut stream: TcpStream,
    addr: SocketAddr,
    acceptor: TlsAcceptor,
) -> Option<Box<dyn Io>> {
    let mut first = [0u8; 1];
    stream.peek(&mut first).await.ok()?;
    if first[0] == 0x16 {
        return match acceptor.accept(stream).await {
            Ok(tls) => Some(Box::new(tls)),
            Err(e) => {
                debug!("API server: TLS handshake with {addr} failed: {e}");
                None
            }
        };
    }
    if addr.ip().to_canonical().is_loopback() {
        return Some(Box::new(stream));
    }
    // Closing a socket with unread data resets it and loses the answer.
    let mut buf = [0u8; 4096];
    let _ = stream.read(&mut buf).await;
    stream.write_all(&https_required()).await.ok()?;
    stream.shutdown().await.ok()?;
    while stream.read(&mut buf).await.is_ok_and(|n| n > 0) {}
    None
}

fn https_required() -> Vec<u8> {
    let body = serde_json::json!({ "error": {
        "code": "https_required",
        "message": "this server takes only HTTPS from the network",
    }})
    .to_string();
    format!(
        "HTTP/1.1 400 Bad Request\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    )
    .into_bytes()
}

// The client's address for `ConnectInfo`, which axum offers only for its own listeners.
#[derive(Clone)]
pub(crate) struct PeerAddr(pub SocketAddr);

impl axum::extract::connect_info::Connected<axum::serve::IncomingStream<'_, Guarded>> for PeerAddr {
    fn connect_info(stream: axum::serve::IncomingStream<'_, Guarded>) -> Self {
        Self(*stream.remote_addr())
    }
}

/// One connection or stream counted against its address while it lasts.
pub(crate) struct PeerSlot {
    peers: Arc<Mutex<HashMap<IpAddr, usize>>>,
    ip: Option<IpAddr>,
}

impl PeerSlot {
    /// Count a connection or stream from `ip`, or `None` when that address
    /// already has `max`.
    pub(crate) fn take(
        peers: &Arc<Mutex<HashMap<IpAddr, usize>>>,
        ip: IpAddr,
        max: usize,
    ) -> Option<Self> {
        // A dual-stack socket reports IPv4 peers as ::ffff:a.b.c.d.
        let ip = ip.to_canonical();
        if ip.is_loopback() {
            return Some(Self {
                peers: peers.clone(),
                ip: None,
            });
        }
        let Ok(mut map) = peers.lock() else {
            return None;
        };
        let count = map.entry(ip).or_insert(0);
        if *count >= max {
            return None;
        }
        *count += 1;
        Some(Self {
            peers: peers.clone(),
            ip: Some(ip),
        })
    }
}

impl Drop for PeerSlot {
    fn drop(&mut self) {
        if let (Some(ip), Ok(mut map)) = (self.ip, self.peers.lock())
            && let Some(count) = map.get_mut(&ip)
        {
            *count = count.saturating_sub(1);
            if *count == 0 {
                map.remove(&ip);
            }
        }
    }
}

/// A connection holding its slot; reading and writing fail once it waited
/// too long, also for a client that never reads its answer.
struct GuardedStream {
    stream: Box<dyn Io>,
    idle: Pin<Box<tokio::time::Sleep>>,
    /// Nothing was read since the last response (or since the connection
    /// was accepted): the next byte starts a request, and the clock.
    answered: bool,
    _permit: OwnedSemaphorePermit,
    _peer: PeerSlot,
}

impl GuardedStream {
    fn new(stream: Box<dyn Io>, permit: OwnedSemaphorePermit, peer: PeerSlot) -> Self {
        Self {
            stream,
            idle: Box::pin(tokio::time::sleep(IDLE_TIMEOUT)),
            answered: true,
            _permit: permit,
            _peer: peer,
        }
    }

    /// `r`, or an error when it waits and the idle time is over.
    fn unless_idle<T>(
        &mut self,
        cx: &mut Context<'_>,
        r: Poll<std::io::Result<T>>,
    ) -> Poll<std::io::Result<T>> {
        if r.is_pending() && self.idle.as_mut().poll(cx).is_ready() {
            return Poll::Ready(Err(std::io::ErrorKind::TimedOut.into()));
        }
        r
    }
}

impl AsyncRead for GuardedStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let this = &mut *self;
        let before = buf.filled().len();
        let r = Pin::new(&mut this.stream).poll_read(cx, buf);
        if r.is_ready() && this.answered && buf.filled().len() > before {
            this.answered = false;
            let deadline = tokio::time::Instant::now() + IDLE_TIMEOUT;
            this.idle.as_mut().reset(deadline);
        }
        this.unless_idle(cx, r)
    }
}

impl AsyncWrite for GuardedStream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        let this = &mut *self;
        let r = Pin::new(&mut this.stream).poll_write(cx, buf);
        if matches!(r, Poll::Ready(Ok(n)) if n > 0) {
            // A slow client downloading a large answer is not idle.
            let deadline = tokio::time::Instant::now() + IDLE_TIMEOUT;
            this.idle.as_mut().reset(deadline);
            this.answered = true;
        }
        this.unless_idle(cx, r)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        let r = Pin::new(&mut self.stream).poll_flush(cx);
        self.unless_idle(cx, r)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        let r = Pin::new(&mut self.stream).poll_shutdown(cx);
        self.unless_idle(cx, r)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use serde_json::{Value, json};

    use super::*;
    use crate::api::Policy;
    use crate::api::http_client::{HttpResponse, request};
    use crate::api::testing::FakeBackend;

    fn start(policy: Policy) -> Result<(ApiServer, Arc<FakeBackend>), std::io::Error> {
        let backend = Arc::new(FakeBackend::new(policy));
        let server = ApiServer::start(
            "127.0.0.1:0".parse().map_err(std::io::Error::other)?,
            backend.clone(),
            None,
        )?;
        Ok((server, backend))
    }

    fn get(
        server: &ApiServer,
        path: &str,
        headers: &[(&str, &str)],
    ) -> std::io::Result<HttpResponse> {
        request(
            server.local_addr(),
            "GET",
            path,
            headers,
            b"",
            Duration::from_secs(5),
        )
    }

    fn json_body(r: &HttpResponse) -> Value {
        serde_json::from_slice(&r.body).unwrap_or(Value::Null)
    }

    fn open_policy() -> Policy {
        Policy {
            token: "tok".into(),
            read_token: "read".into(),
            allow_control: false,
            mcp: true,
            public_dashboard: false,
        }
    }

    #[test]
    fn readings_range() -> std::io::Result<()> {
        let (server, _) = start(open_policy())?;
        let r = get(&server, "/api/v1/readings/range", &[])?;
        assert_eq!(r.status, 200);
        let v = json_body(&r);
        assert_eq!(v["first"], crate::api::testing::NOW - 86_400_000);
        assert_eq!(v["last"], crate::api::testing::NOW);
        Ok(())
    }

    #[test]
    fn rest_read_endpoints() -> std::io::Result<()> {
        let (server, _) = start(open_policy())?;
        let r = get(&server, "/api/v1/readings/latest", &[])?;
        assert_eq!(r.status, 200);
        let v = json_body(&r);
        assert_eq!(v["readings"][0]["temperature"], 23.456);
        assert_eq!(v["readings"][0]["channel"], 0);
        assert_eq!(v["stale"], false);

        let r = get(&server, "/api/v1/readings?hours=2&max_points=10", &[])?;
        assert_eq!(r.status, 200);
        assert_eq!(json_body(&r)["bucket_ms"], 60_000);

        let r = get(
            &server,
            "/api/v1/readings?from=2026-10-17T10:00:00Z&to=2026-10-17T09:00:00Z",
            &[],
        )?;
        assert_eq!(r.status, 400);

        let r = get(&server, "/api/v1/readings.csv?hours=1", &[])?;
        assert_eq!(r.status, 200);
        assert!(
            r.header("content-type")
                .is_some_and(|c| c.starts_with("text/csv"))
        );
        assert!(r.body.starts_with(b"timestamp,unix_ms"), "streamed in full");

        let r = get(&server, "/api/v1/status", &[])?;
        assert_eq!(json_body(&r)["device"]["status"], "ready");

        let r = get(&server, "/metrics", &[])?;
        let text = String::from_utf8_lossy(&r.body);
        assert!(
            text.contains("tower_bridge_temperature_celsius{device=\"SN1\",channel=\"0\"} 23.456"),
            "{text}"
        );
        assert!(text.contains(
            "tower_bridge_alert_active{metric=\"temperature\",channel=\"0\",bound=\"high\"} 1"
        ));

        assert_eq!(get(&server, "/api/v1/openapi.json", &[])?.status, 200);
        assert_eq!(get(&server, "/nope", &[])?.status, 404);
        Ok(())
    }

    #[test]
    fn control_requires_opt_in() -> std::io::Result<()> {
        let (server, backend) = start(open_policy())?;
        let addr = server.local_addr();
        let patch = br#"{"enabled": true, "max": 26.5}"#;
        let ct = [("Content-Type", "application/json")];
        let r = request(
            addr,
            "PATCH",
            "/api/v1/alerts/temperature",
            &ct,
            patch,
            Duration::from_secs(5),
        )?;
        assert_eq!(r.status, 403);

        if let Ok(mut p) = backend.policy.lock() {
            p.allow_control = true;
        }
        let r = request(
            addr,
            "PATCH",
            "/api/v1/alerts/temperature",
            &ct,
            patch,
            Duration::from_secs(5),
        )?;
        assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
        assert_eq!(json_body(&r)["max"], 26.5);
        assert_eq!(json_body(&r)["min"], 18.0, "unspecified fields are kept");

        let r = request(
            addr,
            "PATCH",
            "/api/v1/alerts/temperature",
            &ct,
            br#"{"min": 30, "max": 20}"#,
            Duration::from_secs(5),
        )?;
        assert_eq!(r.status, 400);
        let r = request(
            addr,
            "PATCH",
            "/api/v1/alerts/wind",
            &ct,
            patch,
            Duration::from_secs(5),
        )?;
        assert_eq!(r.status, 404);
        let r = request(
            addr,
            "POST",
            "/api/v1/device/identify",
            &[],
            b"",
            Duration::from_secs(5),
        )?;
        assert_eq!(r.status, 200);
        assert_eq!(backend.identified.lock().map(|n| *n).unwrap_or(0), 1);
        Ok(())
    }

    #[test]
    fn a_slow_rescan_does_not_block_other_requests() -> std::io::Result<()> {
        let (server, backend) = start(open_policy())?;
        if let Ok(mut p) = backend.policy.lock() {
            p.allow_control = true;
        }
        if let Ok(mut d) = backend.rescan_time.lock() {
            *d = Duration::from_millis(1500);
        }
        let addr = server.local_addr();
        let slow = std::thread::spawn(move || {
            request(
                addr,
                "POST",
                "/api/v1/device/rescan",
                &[],
                b"",
                Duration::from_secs(5),
            )
        });
        std::thread::sleep(Duration::from_millis(150));
        let started = std::time::Instant::now();
        assert_eq!(get(&server, "/api/v1/status", &[])?.status, 200);
        assert!(
            started.elapsed() < Duration::from_millis(600),
            "status waited {:?} for the rescan",
            started.elapsed()
        );
        let r = slow
            .join()
            .map_err(|_| std::io::Error::other("rescan thread"))??;
        assert_eq!(r.status, 200);
        assert_eq!(json_body(&r)["status"], "no_module");
        Ok(())
    }

    #[test]
    fn malformed_requests_get_json_errors() -> std::io::Result<()> {
        let (server, backend) = start(open_policy())?;
        if let Ok(mut p) = backend.policy.lock() {
            p.allow_control = true;
        }
        let addr = server.local_addr();
        // No content type on a JSON body.
        let r = request(
            addr,
            "PUT",
            "/api/v1/relay",
            &[],
            br#"{"state":true}"#,
            Duration::from_secs(5),
        )?;
        assert_eq!(r.status, 415);
        assert!(json_body(&r)["error"]["code"].is_string());
        let r = get(&server, "/api/v1/readings?max_points=abc", &[])?;
        assert_eq!(r.status, 400);
        assert!(json_body(&r)["error"]["message"].is_string());
        // Extreme times: an error or data, never a crash.
        let r = get(&server, "/api/v1/readings?to=-9223372036854775808", &[])?;
        assert_eq!(r.status, 400);
        let r = get(&server, "/api/v1/readings?from=-9223372036854775808", &[])?;
        assert_eq!(r.status, 200);
        Ok(())
    }

    #[test]
    fn nfc_endpoints() -> std::io::Result<()> {
        let (server, backend) = start(open_policy())?;
        let addr = server.local_addr();
        let ct = [("Content-Type", "application/json")];
        let put = |body: &[u8]| {
            request(
                addr,
                "PUT",
                "/api/v1/nfc",
                &ct,
                body,
                Duration::from_secs(5),
            )
        };

        let r = get(&server, "/api/v1/nfc", &[])?;
        assert_eq!(r.status, 200);
        assert_eq!(json_body(&r)["url"], Value::Null);
        let status = json_body(&get(&server, "/api/v1/status", &[])?);
        assert_eq!(status["nfc"]["address"], 0x08);
        assert_eq!(status["mqtt"]["status"], "disabled");

        let dashboard = |body: &[u8]| {
            request(
                addr,
                "POST",
                "/api/v1/nfc/dashboard",
                &[],
                body,
                Duration::from_secs(5),
            )
        };
        // Writing needs "Allow changes", like the relay.
        assert_eq!(put(br#"{"url":"hardwario.com"}"#)?.status, 403);
        assert_eq!(dashboard(b"")?.status, 403);
        if let Ok(mut p) = backend.policy.lock() {
            p.allow_control = true;
        }
        let r = put(br#"{"url":" hardwario.com "}"#)?;
        assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
        assert_eq!(
            json_body(&r)["url"],
            "https://hardwario.com",
            "the scheme is added"
        );
        assert_eq!(put(br#"{"url":""}"#)?.status, 400);
        assert_eq!(put(br#"{}"#)?.status, 400);
        let r = dashboard(b"")?;
        assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
        assert!(
            json_body(&r)["url"]
                .as_str()
                .is_some_and(|u| u.starts_with("http://"))
        );
        let r = dashboard(br#"{"metrics":["temperature","co2"],"token":false}"#)?;
        assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
        assert!(
            json_body(&r)["url"]
                .as_str()
                .is_some_and(|u| u.ends_with("/?metrics=temperature,co2"))
        );
        // tower-bridge-cli 1.2.0 to 1.2.2: no channel is all of them, but one
        // channel is not a link this version can write.
        let r = dashboard(br#"{"host":null,"channel":null}"#)?;
        assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
        let r = dashboard(br#"{"channel":1}"#)?;
        assert_eq!(r.status, 400);
        assert!(String::from_utf8_lossy(&r.body).contains("'metrics'"));
        assert_eq!(dashboard(br#"{"channels":[1]}"#)?.status, 400);
        assert_eq!(dashboard(br#"{"metrics":["warmth"]}"#)?.status, 400);

        if let Ok(mut n) = backend.nfc.lock() {
            *n = None;
        }
        assert_eq!(get(&server, "/api/v1/nfc", &[])?.status, 404);
        assert_eq!(put(br#"{"url":"x.io"}"#)?.status, 404);
        Ok(())
    }

    #[test]
    fn relay_endpoints() -> std::io::Result<()> {
        let (server, backend) = start(open_policy())?;
        let addr = server.local_addr();
        let ct = [("Content-Type", "application/json")];
        let send = |method: &str, path: &str, body: &[u8]| {
            request(addr, method, path, &ct, body, Duration::from_secs(5))
        };

        let r = get(&server, "/api/v1/relay", &[])?;
        assert_eq!(r.status, 200);
        assert_eq!(json_body(&r)["state"], Value::Null);
        assert_eq!(
            json_body(&get(&server, "/api/v1/status", &[])?)["relay"]["address"],
            0x3B
        );
        let metrics = String::from_utf8_lossy(&get(&server, "/metrics", &[])?.body).into_owned();
        assert!(
            !metrics.contains("tower_bridge_relay_state"),
            "an unknown state is not exported"
        );

        // Switching needs "Allow changes".
        assert_eq!(
            send("PUT", "/api/v1/relay", br#"{"state":true}"#)?.status,
            403
        );
        if let Ok(mut p) = backend.policy.lock() {
            p.allow_control = true;
        }
        let r = send("PUT", "/api/v1/relay", br#"{"state":true}"#)?;
        assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
        assert_eq!(json_body(&r)["state"], true);
        assert_eq!(
            send("PUT", "/api/v1/relay", br#"{"state":"on"}"#)?.status,
            400
        );
        assert_eq!(send("PUT", "/api/v1/relay", b"{}")?.status, 400);

        let r = send("POST", "/api/v1/relay/pulse", b"")?;
        assert_eq!(r.status, 200);
        assert!(json_body(&r)["pulse_until"].is_number());
        assert_eq!(
            backend.pulsed.lock().ok().and_then(|p| *p),
            Some((None, None))
        );
        let r = send(
            "POST",
            "/api/v1/relay/pulse",
            br#"{"state":false,"duration_ms":1500}"#,
        )?;
        assert_eq!(r.status, 200);
        assert_eq!(
            backend.pulsed.lock().ok().and_then(|p| *p),
            Some((Some(false), Some(Duration::from_millis(1500))))
        );
        assert_eq!(
            send("POST", "/api/v1/relay/pulse", br#"{"duration_ms":-1}"#)?.status,
            400
        );

        if let Ok(mut r) = backend.relay.lock() {
            *r = None;
        }
        assert_eq!(get(&server, "/api/v1/relay", &[])?.status, 404);
        assert_eq!(
            send("PUT", "/api/v1/relay", br#"{"state":true}"#)?.status,
            404
        );
        Ok(())
    }

    #[test]
    fn rejects_foreign_host_and_origin() -> std::io::Result<()> {
        let (server, _) = start(open_policy())?;
        let r = get(&server, "/api/v1/status", &[("Host", "attacker.example")])?;
        assert_eq!(r.status, 403);
        let r = get(
            &server,
            "/api/v1/status",
            &[("Origin", "https://attacker.example")],
        )?;
        assert_eq!(r.status, 403);
        let r = get(
            &server,
            "/api/v1/status",
            &[("Authorization", "Bearer wrong")],
        )?;
        assert_eq!(r.status, 401);
        let r = get(
            &server,
            "/api/v1/status",
            &[
                ("Host", "attacker.example"),
                ("Authorization", "Bearer tok"),
            ],
        )?;
        assert_eq!(r.status, 200, "a valid token is accepted from anywhere");
        Ok(())
    }

    fn mcp_post(
        server: &ApiServer,
        body: &Value,
        headers: &[(&str, &str)],
    ) -> std::io::Result<HttpResponse> {
        let mut h = vec![
            ("Content-Type", "application/json"),
            ("Accept", "application/json, text/event-stream"),
        ];
        h.extend_from_slice(headers);
        request(
            server.local_addr(),
            "POST",
            "/mcp",
            &h,
            body.to_string().as_bytes(),
            Duration::from_secs(5),
        )
    }

    #[test]
    fn mcp_batches_are_bounded() -> std::io::Result<()> {
        let (server, _) = start(open_policy())?;
        let ping = |id: u32| json!({"jsonrpc":"2.0","id":id,"method":"ping"});
        let legacy = [("MCP-Protocol-Version", "2025-03-26")];
        let r = mcp_post(&server, &json!([ping(1), ping(2)]), &legacy)?;
        assert_eq!(r.status, 200);
        assert_eq!(json_body(&r).as_array().map(Vec::len), Some(2));
        let r = mcp_post(&server, &json!([]), &legacy)?;
        assert_eq!(r.status, 400, "an empty batch is invalid");
        let many: Vec<Value> = (0..33).map(ping).collect();
        let r = mcp_post(&server, &Value::Array(many), &legacy)?;
        assert_eq!(r.status, 400, "a batch too long to queue on the bridge");
        Ok(())
    }

    #[test]
    fn mcp_over_http() -> std::io::Result<()> {
        let (server, backend) = start(open_policy())?;
        // Legacy client.
        let r = mcp_post(
            &server,
            &json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}),
            &[],
        )?;
        assert_eq!(r.status, 200);
        assert_eq!(json_body(&r)["result"]["protocolVersion"], "2025-06-18");
        let r = mcp_post(
            &server,
            &json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
            &[("MCP-Protocol-Version", "2025-06-18")],
        )?;
        assert_eq!(r.status, 202);

        // Modern client.
        let call = json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{
            "name":"get_current_readings","arguments":{},
            "_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}}}});
        let headers = [
            ("MCP-Protocol-Version", "2026-07-28"),
            ("Mcp-Method", "tools/call"),
            ("Mcp-Name", "get_current_readings"),
        ];
        let r = mcp_post(&server, &call, &headers)?;
        assert_eq!(r.status, 200);
        let v = json_body(&r);
        assert_eq!(v["result"]["resultType"], "complete");
        assert_eq!(
            v["result"]["structuredContent"]["readings"][0]["humidity_pct"],
            41.3
        );

        let r = mcp_post(&server, &call, &headers[..2])?;
        assert_eq!(r.status, 400, "missing Mcp-Name");
        assert_eq!(json_body(&r)["error"]["code"], mcp_codes::HEADER_MISMATCH);

        let missing = json!({"jsonrpc":"2.0","id":3,"method":"prompts/list","params":{
            "_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}}}});
        let r = mcp_post(
            &server,
            &missing,
            &[
                ("MCP-Protocol-Version", "2026-07-28"),
                ("Mcp-Method", "prompts/list"),
            ],
        )?;
        assert_eq!(r.status, 404);

        assert_eq!(get(&server, "/mcp", &[])?.status, 405);

        // Disabling MCP hides the endpoint.
        if let Ok(mut p) = backend.policy.lock() {
            p.mcp = false;
        }
        assert_eq!(mcp_post(&server, &call, &headers)?.status, 404);
        Ok(())
    }

    #[test]
    fn lan_mode_requires_token() -> std::io::Result<()> {
        let backend = Arc::new(FakeBackend::new(open_policy()));
        let server = match ApiServer::start(
            "0.0.0.0:0".parse().map_err(std::io::Error::other)?,
            backend.clone(),
            None,
        ) {
            Ok(s) => s,
            Err(_) => return Ok(()), // no permission to bind all interfaces in this environment
        };
        let addr: SocketAddr = format!("127.0.0.1:{}", server.local_addr().port())
            .parse()
            .map_err(std::io::Error::other)?;
        let r = request(
            addr,
            "GET",
            "/api/v1/status",
            &[],
            b"",
            Duration::from_secs(5),
        )?;
        assert_eq!(r.status, 401);
        let r = request(
            addr,
            "GET",
            "/api/v1/status",
            &[("Authorization", "Bearer tok")],
            b"",
            Duration::from_secs(5),
        )?;
        assert_eq!(r.status, 200);
        assert_eq!(r.header("x-content-type-options"), Some("nosniff"));
        let r = request(addr, "GET", "/", &[], b"", Duration::from_secs(5))?;
        assert_eq!(r.status, 200);
        assert_eq!(r.header("x-content-type-options"), Some("nosniff"));
        let r = request(addr, "GET", "/d", &[], b"", Duration::from_secs(5))?;
        assert_eq!(r.status, 200);
        assert_eq!(r.header("referrer-policy"), Some("no-referrer"));
        assert!(
            r.header("content-security-policy")
                .is_some_and(|c| c.starts_with("default-src 'self'"))
        );
        let r = request(addr, "GET", "/nothing", &[], b"", Duration::from_secs(5))?;
        assert_eq!(r.status, 401);
        let readings = |addr| {
            request(
                addr,
                "GET",
                "/api/v1/readings",
                &[],
                b"",
                Duration::from_secs(5),
            )
        };
        assert_eq!(readings(addr)?.status, 401);
        if let Ok(mut p) = backend.policy.lock() {
            p.public_dashboard = true;
        }
        assert_eq!(readings(addr)?.status, 200);
        let r = request(
            addr,
            "GET",
            "/api/v1/status",
            &[],
            b"",
            Duration::from_secs(5),
        )?;
        assert_eq!(r.status, 401);
        Ok(())
    }

    #[test]
    fn read_only_token_only_reads() -> std::io::Result<()> {
        let (server, backend) = start(open_policy())?;
        if let Ok(mut p) = backend.policy.lock() {
            p.allow_control = true;
        }
        let send = |method, path, token: &str, body: &[u8]| {
            let auth = format!("Bearer {token}");
            let headers = [
                ("Authorization", auth.as_str()),
                ("Content-Type", "application/json"),
            ];
            request(
                server.local_addr(),
                method,
                path,
                &headers,
                body,
                Duration::from_secs(5),
            )
        };
        assert_eq!(send("GET", "/api/v1/alerts", "read", b"")?.status, 200);
        for (method, path, body) in [
            ("GET", "/api/v1/status", &b""[..]),
            ("GET", "/api/v1/readings.csv", b""),
            ("PUT", "/api/v1/relay", br#"{"state":true}"#),
            ("PATCH", "/api/v1/alerts/humidity", br#"{"enabled":true}"#),
            ("POST", "/mcp", b"{}"),
        ] {
            let r = send(method, path, "read", body)?;
            assert_eq!(r.status, 403, "{method} {path}");
            assert_eq!(json_body(&r)["error"]["code"], "read_only");
        }
        let r = send("PUT", "/api/v1/relay", "tok", br#"{"state":true}"#)?;
        assert_eq!(r.status, 200);
        Ok(())
    }

    #[test]
    fn port_in_use() -> std::io::Result<()> {
        let taken = std::net::TcpListener::bind("127.0.0.1:0")?;
        let backend = Arc::new(FakeBackend::new(open_policy()));
        assert!(ApiServer::start(taken.local_addr()?, backend, None).is_err());
        Ok(())
    }

    #[test]
    fn https_and_local_http_on_one_port() -> std::io::Result<()> {
        use rustls::pki_types::CertificateDer;
        use rustls::pki_types::pem::PemObject;
        use std::io::{Read, Write};
        let dir = tempfile::tempdir()?;
        let cert = dir.path().join("cert.pem");
        let tls = crate::api::tls::load_or_create(&cert, &dir.path().join("key.pem"))?;
        let backend = Arc::new(FakeBackend::new(open_policy()));
        let addr = "127.0.0.1:0".parse().map_err(std::io::Error::other)?;
        let server = ApiServer::start(addr, backend, Some(tls))?;

        let mut roots = rustls::RootCertStore::empty();
        roots
            .add(CertificateDer::from_pem_file(&cert).map_err(std::io::Error::other)?)
            .map_err(std::io::Error::other)?;
        let config = rustls::ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::aws_lc_rs::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .map_err(std::io::Error::other)?
        .with_root_certificates(roots)
        .with_no_client_auth();
        let name = "tower-bridge".try_into().map_err(std::io::Error::other)?;
        let client =
            rustls::ClientConnection::new(Arc::new(config), name).map_err(std::io::Error::other)?;
        let tcp = std::net::TcpStream::connect(server.local_addr())?;
        let mut https = rustls::StreamOwned::new(client, tcp);
        https.write_all(
            b"GET /api/v1/status HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
        )?;
        let mut response = String::new();
        https.read_to_string(&mut response)?;
        assert!(response.starts_with("HTTP/1.1 200"), "{response}");

        let r = get(&server, "/api/v1/status", &[])?;
        assert_eq!(r.status, 200, "plain HTTP from this computer");
        Ok(())
    }

    #[test]
    fn plain_http_from_the_network_is_told_to_use_https() {
        let response = String::from_utf8(https_required()).unwrap_or_default();
        let (head, body) = response.split_once("\r\n\r\n").unwrap_or_default();
        assert!(head.starts_with("HTTP/1.1 400 "), "{head}");
        assert!(head.contains(&format!("content-length: {}", body.len())));
        let v: Value = serde_json::from_str(body).unwrap_or_default();
        assert_eq!(v["error"]["code"], "https_required");
    }

    mod mcp_codes {
        pub use crate::api::mcp::HEADER_MISMATCH;
    }

    #[test]
    fn idle_connections_are_closed_and_requests_still_served() -> std::io::Result<()> {
        use std::io::{Read, Write};
        let (mut server, _) = start(Policy {
            token: "tok".into(),
            read_token: "read".into(),
            allow_control: false,
            mcp: false,
            public_dashboard: false,
        })?;
        let addr = server.local_addr();
        // Says nothing: closed after the idle timeout.
        let mut idle = std::net::TcpStream::connect(addr)?;
        idle.set_read_timeout(Some(Duration::from_secs(8)))?;
        let started = std::time::Instant::now();
        let mut buf = [0u8; 64];
        let n = idle.read(&mut buf).unwrap_or(0);
        assert_eq!(n, 0, "closed without a response");
        assert!(started.elapsed() < Duration::from_secs(6));
        // A real request is answered.
        let mut client = std::net::TcpStream::connect(addr)?;
        client.write_all(b"GET /api/v1/status HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer tok\r\nConnection: close\r\n\r\n")?;
        let mut response = String::new();
        client.read_to_string(&mut response)?;
        assert!(response.starts_with("HTTP/1.1 200"), "{response}");
        server.stop();
        Ok(())
    }

    #[test]
    fn a_client_that_never_reads_its_answer_does_not_hold_a_connection() -> std::io::Result<()> {
        use std::io::Write;
        let (mut server, _) = start(open_policy())?;
        let mut client = std::net::TcpStream::connect(server.local_addr())?;
        client.set_write_timeout(Some(Duration::from_secs(1)))?;
        let one = b"GET /api/v1/openapi.json HTTP/1.1\r\nHost: localhost\r\n\r\n";
        let batch = one.repeat(100);
        let started = std::time::Instant::now();
        // Requests until the answers nobody reads fill the buffers of both
        // sides, then until the server closes the connection.
        let error = loop {
            match client.write_all(&batch) {
                Err(e)
                    if !matches!(
                        e.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    break Some(e);
                }
                _ if started.elapsed() > Duration::from_secs(20) => break None,
                _ => {}
            }
        };
        assert!(error.is_some(), "still open after {:?}", started.elapsed());
        server.stop();
        Ok(())
    }

    #[test]
    fn refusals_by_the_router_are_json_errors_too() -> std::io::Result<()> {
        let (server, backend) = start(open_policy())?;
        if let Ok(mut p) = backend.policy.lock() {
            p.allow_control = true;
        }
        let send = |method: &str, path: &str, body: &[u8]| {
            let addr = server.local_addr();
            request(addr, method, path, &[], body, Duration::from_secs(5))
        };
        let r = send("DELETE", "/api/v1/relay", b"")?;
        assert_eq!(r.status, 405);
        assert_eq!(json_body(&r)["error"]["code"], "method_not_allowed");
        assert_eq!(r.header("allow"), Some("GET,HEAD,PUT"));
        let r = send("GET", "/api/v1/alerts/%FF", b"")?;
        assert_eq!(r.status, 400);
        assert_eq!(json_body(&r)["error"]["code"], "bad_request");
        // A byte over axum's limit of 2 MiB, so all of it is read.
        let r = send("POST", "/api/v1/relay/pulse", &vec![b' '; 2_097_153])?;
        assert_eq!(r.status, 413);
        assert_eq!(json_body(&r)["error"]["code"], "bad_request");
        Ok(())
    }

    #[test]
    fn simultaneous_changes_of_one_rule_are_all_kept() -> std::io::Result<()> {
        let (server, backend) = start(open_policy())?;
        if let Ok(mut p) = backend.policy.lock() {
            p.allow_control = true;
        }
        let addr = server.local_addr();
        for n in 0..20 {
            let bodies = [
                format!(r#"{{"max": {}}}"#, 30 + n),
                format!(r#"{{"cooldown_ms": {}}}"#, 60_000 + n),
            ];
            std::thread::scope(|s| {
                for body in &bodies {
                    s.spawn(move || {
                        request(
                            addr,
                            "PATCH",
                            "/api/v1/alerts/temperature",
                            &[("Content-Type", "application/json")],
                            body.as_bytes(),
                            Duration::from_secs(5),
                        )
                    });
                }
            });
            let rule = json_body(&get(&server, "/api/v1/alerts/temperature", &[])?);
            assert_eq!(rule["max"], 30.0 + f64::from(n));
            assert_eq!(rule["cooldown_ms"], 60_000 + n);
        }
        Ok(())
    }

    #[test]
    fn headers_trickling_in_do_not_hold_a_connection() -> std::io::Result<()> {
        use std::io::{Read, Write};
        let (mut server, _) = start(open_policy())?;
        let mut slow = std::net::TcpStream::connect(server.local_addr())?;
        slow.set_read_timeout(Some(Duration::from_millis(400)))?;
        let started = std::time::Instant::now();
        let request = b"GET /api/v1/status HTTP/1.1\r\nHost: localhost\r\nX-Slow: ";
        let mut closed = false;
        // A byte every 400 ms, each well within the timeout of 3 s.
        for byte in request.iter().chain(std::iter::repeat(&b'a')).take(25) {
            if slow.write_all(&[*byte]).is_err() {
                closed = true;
                break;
            }
            let mut buf = [0u8; 64];
            match slow.read(&mut buf) {
                Ok(_) => {
                    closed = true;
                    break;
                }
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) => {}
                Err(_) => {
                    closed = true;
                    break;
                }
            }
        }
        assert!(closed, "still open after {:?}", started.elapsed());
        assert!(started.elapsed() < Duration::from_secs(6));
        server.stop();
        Ok(())
    }

    fn open_events(server: &ApiServer) -> std::io::Result<std::net::TcpStream> {
        use std::io::Write;
        let mut s = std::net::TcpStream::connect(server.local_addr())?;
        s.set_read_timeout(Some(Duration::from_secs(5)))?;
        s.write_all(b"GET /api/v1/events HTTP/1.1\r\nHost: localhost\r\n\r\n")?;
        Ok(s)
    }

    fn read_until(
        s: &mut std::net::TcpStream,
        done: impl Fn(&str) -> bool,
    ) -> std::io::Result<String> {
        use std::io::Read;
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let mut text = String::new();
        let mut buf = [0u8; 4096];
        while !done(&text) {
            if std::time::Instant::now() > deadline {
                return Err(std::io::ErrorKind::TimedOut.into());
            }
            let n = s.read(&mut buf)?;
            if n == 0 {
                return Err(std::io::ErrorKind::UnexpectedEof.into());
            }
            text.push_str(&String::from_utf8_lossy(&buf[..n]));
        }
        Ok(text)
    }

    fn has_event(text: &str, name: &str) -> bool {
        text.split_once(&format!("event: {name}\n"))
            .is_some_and(|(_, rest)| rest.contains("\n\n"))
    }

    #[test]
    fn events_stream() -> std::io::Result<()> {
        let (server, backend) = start(open_policy())?;
        let mut s = open_events(&server)?;
        let text = read_until(&mut s, |t| has_event(t, "snapshot"))?;
        assert!(text.starts_with("HTTP/1.1 200"), "{text}");
        assert!(text.contains("text/event-stream"), "{text}");
        assert!(text.contains("\"temperature\":23.456"), "{text}");
        assert!(text.contains("\"relay\":"), "{text}");

        let mut r = backend.latest().remove(0);
        r.values.temperature = Some(24.5);
        let _ = backend.events.send(crate::api::ApiEvent::Reading(r));
        let text = read_until(&mut s, |t| has_event(t, "reading"))?;
        assert!(text.contains("\"temperature\":24.5"), "{text}");

        let _ = backend
            .events
            .send(crate::api::ApiEvent::Alert(crate::alerts::AlertEvent {
                ts: 1,
                metric: crate::model::Metric::Temperature,
                channel: 0,
                bound: crate::alerts::Bound::High,
                kind: crate::alerts::AlertKind::Triggered,
                value: 31.0,
                threshold: 30.0,
                notify: true,
                sensor_id: None,
            }));
        let text = read_until(&mut s, |t| has_event(t, "alert"))?;
        assert!(text.contains("\"kind\":\"triggered\""), "{text}");

        let started = std::time::Instant::now();
        read_until(&mut s, |t| t.contains(":\n\n"))?;
        assert!(started.elapsed() < Duration::from_secs(2));
        while started.elapsed() < IDLE_TIMEOUT + Duration::from_secs(1) {
            read_until(&mut s, |t| t.contains(":\n\n"))?;
        }
        Ok(())
    }

    #[test]
    fn the_read_only_token_gets_no_relay_nfc_gps_or_alert_events() -> std::io::Result<()> {
        use std::io::Write;
        let (server, backend) = start(Policy {
            token: "tok".into(),
            read_token: "read".into(),
            allow_control: false,
            mcp: false,
            public_dashboard: false,
        })?;
        let mut s = std::net::TcpStream::connect(server.local_addr())?;
        s.set_read_timeout(Some(Duration::from_secs(5)))?;
        s.write_all(
            b"GET /api/v1/events HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer read\r\n\r\n",
        )?;
        let text = read_until(&mut s, |t| has_event(t, "snapshot"))?;
        assert!(text.starts_with("HTTP/1.1 200"), "{text}");
        for key in ["\"relay\":", "\"nfc\":", "\"gps\":"] {
            assert!(!text.contains(key), "{key} in {text}");
        }
        let _ = backend.events.send(crate::api::ApiEvent::Relay(None));
        let _ = backend.events.send(crate::api::ApiEvent::Nfc(None));
        let _ = backend.events.send(crate::api::ApiEvent::Gps(None));
        let mut r = backend.latest().remove(0);
        r.values.temperature = Some(24.5);
        let _ = backend.events.send(crate::api::ApiEvent::Reading(r));
        let text = read_until(&mut s, |t| has_event(t, "reading"))?;
        for name in ["relay", "nfc", "gps"] {
            assert!(
                !text.contains(&format!("event: {name}\n")),
                "{name} in {text}"
            );
        }
        Ok(())
    }

    #[test]
    fn a_tokenless_stream_ends_when_the_public_dashboard_is_turned_off() -> std::io::Result<()> {
        use std::io::Write;
        let backend = Arc::new(FakeBackend::new(Policy {
            public_dashboard: true,
            ..open_policy()
        }));
        let Ok(server) = ApiServer::start(
            "0.0.0.0:0".parse().map_err(std::io::Error::other)?,
            backend.clone(),
            None,
        ) else {
            return Ok(()); // no permission to bind all interfaces in this environment
        };
        let mut s = std::net::TcpStream::connect(("127.0.0.1", server.local_addr().port()))?;
        s.set_read_timeout(Some(Duration::from_secs(5)))?;
        s.write_all(b"GET /api/v1/events HTTP/1.1\r\nHost: localhost\r\n\r\n")?;
        let text = read_until(&mut s, |t| has_event(t, "snapshot"))?;
        assert!(text.starts_with("HTTP/1.1 200"), "{text}");
        assert!(!text.contains("\"relay\":"), "{text}");
        if let Ok(mut p) = backend.policy.lock() {
            p.public_dashboard = false;
        }
        let _ = backend
            .events
            .send(crate::api::ApiEvent::Alerts(Vec::new()));
        read_until(&mut s, |t| t.starts_with("0\r\n\r\n"))?;
        Ok(())
    }

    #[test]
    fn events_are_limited() -> std::io::Result<()> {
        let (server, _) = start(open_policy())?;
        let mut open = Vec::new();
        for _ in 0..MAX_STREAMS {
            let mut s = open_events(&server)?;
            read_until(&mut s, |t| has_event(t, "snapshot"))?;
            open.push(s);
        }
        let r = get(&server, "/api/v1/events", &[])?;
        assert_eq!(r.status, 503);
        assert_eq!(json_body(&r)["error"]["code"], "too_many_streams");

        drop(open.pop());
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            let mut s = open_events(&server)?;
            if read_until(&mut s, |t| t.contains("\r\n"))?.starts_with("HTTP/1.1 200") {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "no stream after one closed"
            );
            std::thread::sleep(Duration::from_millis(100));
        }
        Ok(())
    }

    #[test]
    fn stopping_the_server_ends_streams() -> std::io::Result<()> {
        let (mut server, _) = start(open_policy())?;
        let mut s = open_events(&server)?;
        read_until(&mut s, |t| has_event(t, "snapshot"))?;
        let started = std::time::Instant::now();
        server.stop();
        let end = read_until(&mut s, |_| false).err().map(|e| e.kind());
        assert!(
            end.is_some_and(|k| k != std::io::ErrorKind::TimedOut),
            "still streaming"
        );
        assert!(started.elapsed() < Duration::from_secs(3));
        Ok(())
    }

    #[test]
    fn one_address_gets_a_share_of_the_connections() {
        let peers = Arc::default();
        let lan: IpAddr = [192, 168, 1, 20].into();
        let slots: Vec<PeerSlot> = (0..MAX_PER_PEER)
            .filter_map(|_| PeerSlot::take(&peers, lan, MAX_PER_PEER))
            .collect();
        assert_eq!(slots.len(), MAX_PER_PEER);
        assert!(PeerSlot::take(&peers, lan, MAX_PER_PEER).is_none());
        // The same address seen through a dual-stack socket.
        let mapped = IpAddr::V6(std::net::Ipv4Addr::new(192, 168, 1, 20).to_ipv6_mapped());
        assert!(PeerSlot::take(&peers, mapped, MAX_PER_PEER).is_none());
        assert!(PeerSlot::take(&peers, [192, 168, 1, 21].into(), MAX_PER_PEER).is_some());
        assert!(PeerSlot::take(&peers, [127, 0, 0, 1].into(), MAX_PER_PEER).is_some());
        drop(slots);
        assert!(PeerSlot::take(&peers, lan, MAX_PER_PEER).is_some());
        assert!(peers.lock().map(|m| m.is_empty()).unwrap_or(false));
    }
}
