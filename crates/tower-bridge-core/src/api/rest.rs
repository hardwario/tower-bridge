//! REST endpoints, Prometheus metrics and the MCP HTTP endpoint.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::rejection::{BytesRejection, JsonRejection, PathRejection, QueryRejection};
use axum::extract::{ConnectInfo, Path, Query, Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{Semaphore, watch};

use super::mcp::{self, McpServer, RpcError};
use super::security::{self, Access};
use super::server::{PeerAddr, PeerSlot};
use super::{ApiBackend, ApiError, ApiEvent, format_time, metric_from_str, parse_time};
use crate::alerts::{AlertRule, Bound};
use crate::model::{Metric, Reading};
use crate::relay::{RelayInfo, pulse_from_ms};

#[derive(Clone)]
pub(crate) struct Ctx {
    pub backend: Arc<dyn ApiBackend>,
    pub mcp: Arc<McpServer>,
    pub lan: bool,
    pub streams: Arc<Semaphore>,
    pub read_streams: Arc<Semaphore>,
    pub read_peers: Arc<Mutex<HashMap<IpAddr, usize>>>,
    pub stopping: watch::Receiver<bool>,
}

pub(crate) const MAX_STREAMS: usize = 8;
// Leaves streams for the full token however many phones are open.
pub(crate) const MAX_READ_STREAMS: usize = 6;
const MAX_READ_STREAMS_PER_PEER: usize = 2;
const READ_ONLY_PATHS: [&str; 3] = ["/api/v1/events", "/api/v1/readings", "/api/v1/alerts"];
// Shorter than the server's idle timeout, which would close a quiet stream.
const KEEP_ALIVE: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 15 });

pub(crate) struct HttpError {
    status: StatusCode,
    code: &'static str,
    message: String,
}

impl HttpError {
    fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            status,
            code,
            message: message.into(),
        }
    }

    fn bad_request(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "bad_request", message)
    }
}

impl From<ApiError> for HttpError {
    fn from(e: ApiError) -> Self {
        let (status, code) = match &e {
            ApiError::NotFound(_) => (StatusCode::NOT_FOUND, "not_found"),
            ApiError::BadRequest(_) => (StatusCode::BAD_REQUEST, "bad_request"),
            ApiError::Forbidden(_) => (StatusCode::FORBIDDEN, "forbidden"),
            ApiError::Unavailable(_) => (StatusCode::SERVICE_UNAVAILABLE, "unavailable"),
            ApiError::Internal(_) => (StatusCode::INTERNAL_SERVER_ERROR, "internal"),
        };
        Self::new(status, code, e.to_string())
    }
}

impl IntoResponse for HttpError {
    fn into_response(self) -> Response {
        let mut r = (
            self.status,
            Json(json!({ "error": { "code": self.code, "message": self.message } })),
        )
            .into_response();
        if self.status == StatusCode::UNAUTHORIZED {
            r.headers_mut()
                .insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
        }
        r
    }
}

type HttpResult<T> = Result<T, HttpError>;

/// Malformed bodies and parameters get the JSON error format too.
impl From<JsonRejection> for HttpError {
    fn from(e: JsonRejection) -> Self {
        Self::new(e.status(), "bad_request", e.body_text())
    }
}

impl From<QueryRejection> for HttpError {
    fn from(e: QueryRejection) -> Self {
        Self::new(e.status(), "bad_request", e.body_text())
    }
}

impl From<PathRejection> for HttpError {
    fn from(e: PathRejection) -> Self {
        Self::new(e.status(), "bad_request", e.body_text())
    }
}

impl From<BytesRejection> for HttpError {
    fn from(e: BytesRejection) -> Self {
        Self::new(e.status(), "bad_request", e.body_text())
    }
}

async fn blocking<T, F>(f: F) -> HttpResult<T>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, ApiError> + Send + 'static,
{
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| HttpError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()))?
        .map_err(Into::into)
}

macro_rules! dashboard_file {
    ($name:literal, $type:literal) => {
        get(|| async {
            (
                [
                    (header::CONTENT_TYPE, $type),
                    (header::CACHE_CONTROL, "no-cache"),
                ],
                include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/dashboard/", $name)),
            )
        })
    };
}

pub(crate) fn router(ctx: Ctx) -> Router {
    Router::new()
        .route("/api/v1", get(index))
        .route("/api/v1/status", get(status))
        .route("/api/v1/readings/latest", get(latest))
        .route("/api/v1/readings", get(readings))
        .route("/api/v1/readings/range", get(readings_range))
        .route("/api/v1/readings.csv", get(readings_csv))
        .route("/api/v1/events", get(events))
        .route("/api/v1/alerts", get(alerts))
        .route("/api/v1/alerts/log", get(alert_log))
        .route(
            "/api/v1/alerts/{metric}",
            get(alert_rule)
                .put(update_alert_rule)
                .patch(update_alert_rule),
        )
        .route("/api/v1/device/identify", post(identify))
        .route("/api/v1/device/rescan", post(rescan))
        .route("/api/v1/relay", get(relay).put(set_relay))
        .route("/api/v1/gps", get(gps))
        .route("/api/v1/nfc", get(nfc).put(write_nfc))
        .route("/api/v1/nfc/dashboard", post(write_dashboard_link))
        .route("/api/v1/relay/pulse", post(pulse_relay))
        .route("/api/v1/openapi.json", get(openapi))
        .route("/metrics", get(metrics))
        .route(
            "/mcp",
            post(mcp_post)
                .get(mcp_method_not_allowed)
                .delete(mcp_method_not_allowed),
        )
        .fallback(not_found)
        .method_not_allowed_fallback(method_not_allowed)
        .layer(middleware::from_fn_with_state(ctx.clone(), guard))
        // No guard: the page's token is in the address fragment, which browsers never send.
        .route(
            "/",
            dashboard_file!("dashboard.html", "text/html; charset=utf-8"),
        )
        .route(
            "/d",
            dashboard_file!("dashboard.html", "text/html; charset=utf-8"),
        )
        .route(
            "/d/dashboard.js",
            dashboard_file!("dashboard.js", "text/javascript; charset=utf-8"),
        )
        .route(
            "/d/dashboard.css",
            dashboard_file!("dashboard.css", "text/css; charset=utf-8"),
        )
        .layer(middleware::map_response(security_headers))
        .with_state(ctx)
}

async fn security_headers(mut res: Response) -> Response {
    let h = res.headers_mut();
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'self'; img-src 'self' data:; font-src 'self' data:; style-src 'self'; \
             frame-ancestors 'none'; base-uri 'none'; form-action 'none'",
        ),
    );
    res
}

async fn guard(State(ctx): State<Ctx>, req: Request, next: Next) -> Response {
    match security::check(req.headers(), &ctx.backend.policy(), ctx.lan) {
        Access::Token | Access::Local => next.run(req).await,
        Access::ReadOnly
            if req.method() == Method::GET && READ_ONLY_PATHS.contains(&req.uri().path()) =>
        {
            next.run(req).await
        }
        Access::ReadOnly if !req.headers().contains_key(header::AUTHORIZATION) => HttpError::new(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "access token required",
        )
        .into_response(),
        Access::ReadOnly => HttpError::new(
            StatusCode::FORBIDDEN,
            "read_only",
            "the read-only token reads only the live events, the readings and the alerts",
        )
        .into_response(),
        Access::Denied(status, message) => {
            HttpError::new(status, "unauthorized", message).into_response()
        }
    }
}

fn require_control(ctx: &Ctx) -> HttpResult<()> {
    if ctx.backend.policy().allow_control {
        Ok(())
    } else {
        Err(HttpError::new(
            StatusCode::FORBIDDEN,
            "control_disabled",
            "Changes are disabled. Enable \"Allow changes\" in TOWER Bridge settings.",
        ))
    }
}

async fn not_found() -> HttpError {
    HttpError::new(StatusCode::NOT_FOUND, "not_found", "no such endpoint")
}

async fn method_not_allowed(method: Method) -> HttpError {
    HttpError::new(
        StatusCode::METHOD_NOT_ALLOWED,
        "method_not_allowed",
        format!("this endpoint does not accept {method}"),
    )
}

async fn index(State(ctx): State<Ctx>) -> Json<Value> {
    let info = ctx.backend.info();
    let policy = ctx.backend.policy();
    Json(json!({
        "name": info.name,
        "version": info.version,
        "endpoints": {
            "status": "/api/v1/status",
            "latest": "/api/v1/readings/latest",
            "history": "/api/v1/readings?hours=24",
            "range": "/api/v1/readings/range",
            "csv": "/api/v1/readings.csv?hours=24",
            "events": "/api/v1/events",
            "alerts": "/api/v1/alerts",
            "alert_log": "/api/v1/alerts/log",
            "relay": "/api/v1/relay",
            "gps": "/api/v1/gps",
            "nfc": "/api/v1/nfc",
            "metrics": "/metrics",
            "openapi": "/api/v1/openapi.json",
            "mcp": if policy.mcp { Some("/mcp") } else { None },
        },
        "allow_control": policy.allow_control,
    }))
}

async fn status(State(ctx): State<Ctx>) -> Json<Value> {
    let info = ctx.backend.info();
    let policy = ctx.backend.policy();
    Json(json!({
        "name": info.name,
        "version": info.version,
        "device": ctx.backend.device(),
        "relay": ctx.backend.relay(),
        "nfc": ctx.backend.nfc(),
        "mqtt": ctx.backend.mqtt(),
        "latest_ts": ctx.backend.latest().iter().map(|r| r.ts).max(),
        "sample_interval_ms": ctx.backend.sample_interval_ms(),
        "active_alerts": ctx.backend.active_alerts(),
        "mcp": policy.mcp,
        "allow_control": policy.allow_control,
    }))
}

/// The latest reading of each I2C channel.
async fn latest(State(ctx): State<Ctx>) -> HttpResult<Json<Value>> {
    let latest = ctx.backend.latest();
    let ts =
        latest.iter().map(|r| r.ts).max().ok_or_else(|| {
            HttpError::new(StatusCode::NOT_FOUND, "no_data", "no measurement yet")
        })?;
    let mut readings = Vec::with_capacity(latest.len());
    for r in &latest {
        let mut v = serde_json::to_value(r).map_err(|e| {
            HttpError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string())
        })?;
        v["time"] = json!(format_time(r.ts));
        readings.push(v);
    }
    Ok(Json(json!({
        "ts": ts,
        "time": format_time(ts),
        "stale": !ctx.backend.device().is_ready(),
        "readings": readings,
    })))
}

async fn events(
    State(ctx): State<Ctx>,
    ConnectInfo(PeerAddr(peer)): ConnectInfo<PeerAddr>,
    headers: HeaderMap,
) -> HttpResult<Response> {
    let too_many = |limit: String| {
        HttpError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "too_many_streams",
            format!("at most {limit} can be open at once"),
        )
    };
    let read_permit = match security::check(&headers, &ctx.backend.policy(), ctx.lan) {
        Access::ReadOnly => Some((
            PeerSlot::take(&ctx.read_peers, peer.ip(), MAX_READ_STREAMS_PER_PEER).ok_or_else(
                || {
                    too_many(format!(
                        "{MAX_READ_STREAMS_PER_PEER} event streams per address"
                    ))
                },
            )?,
            ctx.read_streams
                .clone()
                .try_acquire_owned()
                .map_err(|_| too_many(format!("{MAX_READ_STREAMS} event streams")))?,
        )),
        _ => None,
    };
    let permit = ctx
        .streams
        .clone()
        .try_acquire_owned()
        .map_err(|_| too_many(format!("{MAX_STREAMS} event streams")))?;
    // The read-only token sees readings, the device state and the active alerts only.
    let full = read_permit.is_none();
    let permit = (permit, read_permit);
    let rx = ctx
        .backend
        .subscribe()
        .ok_or_else(|| ApiError::Unavailable("no live events".into()))?;
    let policy = ctx.backend.policy();
    let token = (policy.token, policy.read_token, policy.public_dashboard);
    let first = snapshot(ctx.backend.as_ref(), full);
    let state = (rx, permit, ctx.backend.clone(), token);
    let changes =
        futures_util::stream::unfold(state, move |(mut rx, permit, backend, token)| async move {
            let event = loop {
                match rx.recv().await {
                    Ok(e) if full || e.read_only() => break sse_event(e),
                    Ok(_) => continue,
                    Err(RecvError::Lagged(_)) => {
                        rx = rx.resubscribe();
                        break snapshot(backend.as_ref(), full);
                    }
                    Err(RecvError::Closed) => return None,
                }
            };
            let policy = backend.policy();
            ((policy.token, policy.read_token, policy.public_dashboard) == token)
                .then_some((event, (rx, permit, backend, token)))
        });
    let mut stopping = ctx.stopping.clone();
    use futures_util::StreamExt as _;
    let stream = futures_util::stream::iter([first])
        .chain(changes)
        .take_until(async move {
            let _ = stopping.wait_for(|s| *s).await;
        });
    Ok(Sse::new(stream)
        .keep_alive(KeepAlive::new().interval(KEEP_ALIVE))
        .into_response())
}

fn snapshot(backend: &dyn ApiBackend, full: bool) -> Result<Event, axum::Error> {
    let mut data = json!({
        "device": backend.device(),
        "readings": backend.latest(),
        "active_alerts": backend.active_alerts(),
        "temperature_unit": if backend.fahrenheit() { "fahrenheit" } else { "celsius" },
    });
    if full {
        data["relay"] = json!(backend.relay());
        data["nfc"] = json!(backend.nfc());
        data["gps"] = json!(backend.gps());
    }
    Event::default().event("snapshot").json_data(data)
}

fn sse_event(e: ApiEvent) -> Result<Event, axum::Error> {
    match e {
        ApiEvent::Reading(r) => Event::default().event("reading").json_data(r),
        ApiEvent::Device(d) => Event::default().event("device").json_data(d),
        ApiEvent::Alerts(a) => Event::default().event("alerts").json_data(a),
        ApiEvent::Relay(r) => Event::default().event("relay").json_data(r),
        ApiEvent::Nfc(n) => Event::default().event("nfc").json_data(n),
        ApiEvent::Gps(g) => Event::default().event("gps").json_data(g),
        ApiEvent::Alert(a) => Event::default().event("alert").json_data(a),
    }
}

#[derive(Debug, Default, Deserialize)]
struct RangeQuery {
    from: Option<String>,
    to: Option<String>,
    hours: Option<f64>,
    #[serde(alias = "maxPoints")]
    max_points: Option<usize>,
}

fn range(q: &RangeQuery) -> HttpResult<(i64, i64)> {
    let now = crate::acquisition::unix_ms();
    let to = match &q.to {
        Some(t) => {
            parse_time(t).ok_or_else(|| HttpError::bad_request(format!("invalid 'to': {t}")))?
        }
        None => now,
    };
    let from = match (&q.from, q.hours) {
        (Some(f), _) => {
            parse_time(f).ok_or_else(|| HttpError::bad_request(format!("invalid 'from': {f}")))?
        }
        (None, Some(h)) if h.is_finite() && h > 0.0 => to.saturating_sub((h * 3_600_000.0) as i64),
        (None, Some(_)) => return Err(HttpError::bad_request("'hours' must be positive")),
        (None, None) => to.saturating_sub(86_400_000),
    };
    if from >= to {
        return Err(HttpError::bad_request("'from' must be before 'to'"));
    }
    Ok((from, to))
}

async fn readings(
    State(ctx): State<Ctx>,
    q: Result<Query<RangeQuery>, QueryRejection>,
) -> HttpResult<Json<Value>> {
    let Query(q) = q?;
    let (from, to) = range(&q)?;
    let max_points = q.max_points.unwrap_or(500).clamp(2, 5000);
    let backend = ctx.backend.clone();
    let h = blocking(move || backend.history(from, to, max_points)).await?;
    Ok(Json(serde_json::to_value(h).unwrap_or_default()))
}

async fn readings_range(State(ctx): State<Ctx>) -> HttpResult<Response> {
    let backend = ctx.backend.clone();
    Ok(match blocking(move || backend.data_range()).await? {
        Some((first, last)) => Json(json!({ "first": first, "last": last })).into_response(),
        None => StatusCode::NO_CONTENT.into_response(),
    })
}

async fn readings_csv(
    State(ctx): State<Ctx>,
    q: Result<Query<RangeQuery>, QueryRejection>,
) -> HttpResult<Response> {
    let Query(q) = q?;
    let (from, to) = range(&q)?;
    let backend = ctx.backend.clone();
    // Streamed in chunks as the rows are read: a long range would otherwise
    // be held in memory whole, once per request.
    let (tx, mut rx) = tokio::sync::mpsc::channel::<std::io::Result<Bytes>>(4);
    let export = tokio::task::spawn_blocking(move || {
        let mut out = ChunkWriter {
            buf: Vec::with_capacity(ChunkWriter::SIZE),
            tx,
            sent: false,
        };
        let r = backend.csv(from, to, &mut out);
        match &r {
            Ok(()) => {
                let _ = std::io::Write::flush(&mut out);
            }
            Err(e) => {
                tracing::warn!("CSV export failed: {e}");
                // Already streaming: end the response with an error, so the
                // client sees a broken download rather than a short file.
                // Otherwise nothing is sent and the request gets the error.
                if out.sent {
                    let _ = out
                        .tx
                        .blocking_send(Err(std::io::Error::other(e.to_string())));
                }
            }
        }
        r
    });
    let Some(first) = rx.recv().await else {
        // Nothing written: it failed before the first row.
        let result = export.await.map_err(|e| {
            HttpError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string())
        })?;
        result?;
        return Ok(StatusCode::NO_CONTENT.into_response());
    };
    use futures_util::StreamExt as _;
    let rest =
        futures_util::stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|c| (c, rx)) });
    let body = axum::body::Body::from_stream(futures_util::stream::iter([first]).chain(rest));
    Ok((
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=\"tower-bridge.csv\"",
            ),
        ],
        body,
    )
        .into_response())
}

/// Hands what is written to the response in chunks; fails once the client
/// went away, which ends the export.
struct ChunkWriter {
    buf: Vec<u8>,
    tx: tokio::sync::mpsc::Sender<std::io::Result<Bytes>>,
    /// A chunk went out: the response has started.
    sent: bool,
}

impl ChunkWriter {
    const SIZE: usize = 64 * 1024;
}

impl std::io::Write for ChunkWriter {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.buf.extend_from_slice(data);
        if self.buf.len() >= Self::SIZE {
            self.flush()?;
        }
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        if self.buf.is_empty() {
            return Ok(());
        }
        let chunk = Bytes::from(std::mem::replace(
            &mut self.buf,
            Vec::with_capacity(Self::SIZE),
        ));
        self.sent = true;
        self.tx
            .blocking_send(Ok(chunk))
            .map_err(|_| std::io::Error::from(std::io::ErrorKind::BrokenPipe))
    }
}

async fn alerts(State(ctx): State<Ctx>) -> Json<Value> {
    Json(json!({
        "rules": ctx.backend.alert_rules(),
        "active": ctx.backend.active_alerts(),
    }))
}

#[derive(Deserialize)]
struct LogQuery {
    limit: Option<usize>,
}

async fn alert_log(
    State(ctx): State<Ctx>,
    q: Result<Query<LogQuery>, QueryRejection>,
) -> HttpResult<Json<Value>> {
    let Query(q) = q?;
    let limit = q.limit.unwrap_or(50).clamp(1, 1000);
    let backend = ctx.backend.clone();
    let log = blocking(move || backend.alert_log(limit)).await?;
    Ok(Json(serde_json::to_value(log).unwrap_or_default()))
}

fn parse_metric(s: &str) -> HttpResult<Metric> {
    metric_from_str(s).ok_or_else(|| {
        HttpError::new(
            StatusCode::NOT_FOUND,
            "not_found",
            format!("unknown metric: {s}"),
        )
    })
}

async fn alert_rule(
    State(ctx): State<Ctx>,
    metric: Result<Path<String>, PathRejection>,
) -> HttpResult<Json<AlertRule>> {
    let m = parse_metric(&metric?)?;
    Ok(Json(ctx.backend.alert_rules().get(m).clone()))
}

/// Merge the given fields into the current rule (PUT and PATCH alike).
async fn update_alert_rule(
    State(ctx): State<Ctx>,
    metric: Result<Path<String>, PathRejection>,
    patch: Result<Json<Value>, JsonRejection>,
) -> HttpResult<Json<AlertRule>> {
    let Json(patch) = patch?;
    require_control(&ctx)?;
    let m = parse_metric(&metric?)?;
    let Value::Object(fields) = patch else {
        return Err(HttpError::bad_request("expected a JSON object"));
    };
    if let Some(k) = fields.keys().find(|k| {
        !matches!(
            k.as_str(),
            "enabled" | "min" | "max" | "hysteresis" | "cooldown_ms" | "notify_recovery"
        )
    }) {
        return Err(HttpError::bad_request(format!("unknown field: {k}")));
    }
    let backend = ctx.backend.clone();
    let rules = blocking(move || {
        backend.update_alert_rule(m, &|rule| {
            *rule = merge_rule(rule, &fields).map_err(ApiError::BadRequest)?;
            Ok(())
        })
    })
    .await?;
    Ok(Json(rules.get(m).clone()))
}

/// `current` with the given fields replaced, when the result makes sense.
fn merge_rule(
    current: &AlertRule,
    fields: &serde_json::Map<String, Value>,
) -> Result<AlertRule, String> {
    let mut merged = serde_json::to_value(current).unwrap_or_default();
    for (k, v) in fields {
        merged[k] = v.clone();
    }
    let rule: AlertRule = serde_json::from_value(merged).map_err(|e| e.to_string())?;
    if rule.hysteresis < 0.0 {
        return Err("hysteresis must not be negative".into());
    }
    if let (Some(lo), Some(hi)) = (rule.min, rule.max)
        && lo >= hi
    {
        return Err("min must be lower than max".into());
    }
    Ok(rule)
}

// Both wait for the bridge (seconds); off the async runtime, so other
// requests keep being served meanwhile.
async fn identify(State(ctx): State<Ctx>) -> HttpResult<Json<Value>> {
    require_control(&ctx)?;
    let backend = ctx.backend.clone();
    blocking(move || backend.identify()).await?;
    Ok(Json(json!({ "ok": true })))
}

async fn rescan(State(ctx): State<Ctx>) -> HttpResult<Json<Value>> {
    require_control(&ctx)?;
    let backend = ctx.backend.clone();
    let outcome = blocking(move || backend.rescan()).await?;
    let mut body = serde_json::to_value(outcome).unwrap_or_default();
    body["ok"] = json!(true);
    Ok(Json(body))
}

fn no_relay() -> HttpError {
    HttpError::new(
        StatusCode::NOT_FOUND,
        "no_relay",
        "no Relay Module is connected",
    )
}

async fn gps(State(ctx): State<Ctx>) -> HttpResult<Json<crate::gps::GpsInfo>> {
    ctx.backend.gps().map(Json).ok_or_else(|| {
        HttpError::new(
            StatusCode::NOT_FOUND,
            "no_gps",
            "no GPS Module is connected",
        )
    })
}

fn no_nfc() -> HttpError {
    HttpError::new(StatusCode::NOT_FOUND, "no_nfc", "no NFC Tag is connected")
}

async fn nfc(State(ctx): State<Ctx>) -> HttpResult<Json<crate::nfc::NfcInfo>> {
    ctx.backend.nfc().map(Json).ok_or_else(no_nfc)
}

/// `{"url": "https://..."}`; `https://` is added when the scheme is missing.
async fn write_nfc(
    State(ctx): State<Ctx>,
    body: Result<Json<Value>, JsonRejection>,
) -> HttpResult<Json<crate::nfc::NfcInfo>> {
    require_control(&ctx)?;
    let Json(body) = body?;
    let url = body
        .get("url")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|u| !u.is_empty())
        .map(crate::nfc::with_scheme)
        .ok_or_else(|| HttpError::bad_request("'url' (a web address) is required"))?;
    if ctx.backend.nfc().is_none() {
        return Err(no_nfc());
    }
    let backend = ctx.backend.clone();
    Ok(Json(blocking(move || backend.write_nfc(url)).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DashboardLink {
    host: Option<String>,
    #[serde(default)]
    metrics: Vec<Metric>,
    token: Option<bool>,
    /// `tower-bridge-cli` 1.2.0 to 1.2.2 always sends it, `null` for all
    /// channels.
    channel: Option<Value>,
}

async fn write_dashboard_link(
    State(ctx): State<Ctx>,
    body: Result<Bytes, BytesRejection>,
) -> HttpResult<Json<crate::nfc::NfcInfo>> {
    require_control(&ctx)?;
    let body = body?;
    let body: &[u8] = if body.iter().all(u8::is_ascii_whitespace) {
        b"{}"
    } else {
        &body
    };
    let link: DashboardLink =
        serde_json::from_slice(body).map_err(|e| HttpError::bad_request(e.to_string()))?;
    if link.channel.is_some() {
        return Err(HttpError::bad_request(
            "the link no longer shows one channel; choose its values with 'metrics' (tower-bridge-cli 1.3.0 or later: --metrics) or leave the channel out",
        ));
    }
    let url = ctx
        .backend
        .dashboard_link(link.host, &link.metrics, link.token.unwrap_or(true))?;
    write_nfc(State(ctx), Ok(Json(json!({ "url": url })))).await
}

async fn relay(State(ctx): State<Ctx>) -> HttpResult<Json<RelayInfo>> {
    ctx.backend.relay().map(Json).ok_or_else(no_relay)
}

fn state_field(body: &Value) -> HttpResult<Option<bool>> {
    match body.get("state") {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_bool()
            .map(Some)
            .ok_or_else(|| HttpError::bad_request("'state' must be true or false")),
    }
}

/// `{"state": true | false}`
async fn set_relay(
    State(ctx): State<Ctx>,
    body: Result<Json<Value>, JsonRejection>,
) -> HttpResult<Json<RelayInfo>> {
    require_control(&ctx)?;
    let Json(body) = body?;
    let state = state_field(&body)?
        .ok_or_else(|| HttpError::bad_request("'state' (true or false) is required"))?;
    if ctx.backend.relay().is_none() {
        return Err(no_relay());
    }
    let backend = ctx.backend.clone();
    Ok(Json(blocking(move || backend.set_relay(state)).await?))
}

/// `{"state"?: true | false, "duration_ms"?: number}`; an empty body is fine.
async fn pulse_relay(
    State(ctx): State<Ctx>,
    body: Result<Bytes, BytesRejection>,
) -> HttpResult<Json<RelayInfo>> {
    require_control(&ctx)?;
    let body = body?;
    let body: Value = if body.iter().all(u8::is_ascii_whitespace) {
        json!({})
    } else {
        serde_json::from_slice(&body).map_err(|e| HttpError::bad_request(e.to_string()))?
    };
    let state = state_field(&body)?;
    let duration = match body.get("duration_ms") {
        None | Some(Value::Null) => None,
        Some(v) => Some(v.as_f64().and_then(pulse_from_ms).ok_or_else(|| {
            HttpError::bad_request("'duration_ms' must be a positive number of milliseconds")
        })?),
    };
    if ctx.backend.relay().is_none() {
        return Err(no_relay());
    }
    let backend = ctx.backend.clone();
    Ok(Json(
        blocking(move || backend.pulse_relay(state, duration)).await?,
    ))
}

async fn openapi(State(ctx): State<Ctx>) -> Json<Value> {
    Json(super::openapi::document(&ctx.backend.info()))
}

fn escape_label(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
}

fn sensor_label(sensor_id: Option<&str>) -> String {
    sensor_id
        .map(|id| format!(",sensor_id=\"{}\"", escape_label(id)))
        .unwrap_or_default()
}

async fn metrics(State(ctx): State<Ctx>) -> Response {
    let mut out = String::new();
    let device = ctx.backend.device();
    let ready = device.is_ready();
    let _ = writeln!(
        out,
        "# HELP tower_bridge_device_ready Whether the bridge and sensors are working."
    );
    let _ = writeln!(out, "# TYPE tower_bridge_device_ready gauge");
    let _ = writeln!(out, "tower_bridge_device_ready {}", u8::from(ready));
    let latest = if ready {
        ctx.backend.latest()
    } else {
        Vec::new()
    };
    type Gauge = (&'static str, &'static str, fn(&Reading) -> Option<f64>);
    let gauges: [Gauge; 9] = [
        ("temperature_celsius", "Temperature", |r| {
            r.values.temperature
        }),
        ("relative_humidity_percent", "Relative humidity", |r| {
            r.values.humidity
        }),
        ("illuminance_lux", "Illuminance", |r| r.values.illuminance),
        ("pressure_pascals", "Barometric pressure", |r| {
            r.values.pressure
        }),
        ("altitude_meters", "Altitude estimated from pressure", |r| {
            r.altitude
        }),
        ("co2_ppm", "CO2 concentration", |r| r.values.co2),
        ("voc_ppb", "Total volatile organic compounds", |r| {
            r.values.voc
        }),
        ("eco2_ppm", "Equivalent CO2 estimated from the VOCs", |r| {
            r.values.eco2
        }),
        (
            "last_reading_timestamp_seconds",
            "Time of the latest reading",
            |r| Some(r.ts as f64 / 1000.0),
        ),
    ];
    // One sample per series, all of a metric under one HELP and TYPE.
    for (name, help, value) in gauges {
        let samples: Vec<(&Reading, f64)> = latest
            .iter()
            .filter_map(|r| value(r).map(|v| (r, v)))
            .collect();
        if samples.is_empty() {
            continue;
        }
        let _ = writeln!(out, "# HELP tower_bridge_{name} {help}.");
        let _ = writeln!(out, "# TYPE tower_bridge_{name} gauge");
        for (r, v) in samples {
            let _ = writeln!(
                out,
                "tower_bridge_{name}{{device=\"{}\",channel=\"{}\"{}}} {v}",
                escape_label(&r.device),
                r.channel,
                sensor_label(r.sensor_id.as_deref())
            );
        }
    }
    // Unknown (never switched) is left out rather than guessed.
    if let Some((channel, state)) = ctx
        .backend
        .relay()
        .and_then(|r| r.state.map(|s| (r.channel, s)))
    {
        let _ = writeln!(
            out,
            "# HELP tower_bridge_relay_state Relay Module state: 1 true, 0 false."
        );
        let _ = writeln!(out, "# TYPE tower_bridge_relay_state gauge");
        let _ = writeln!(
            out,
            "tower_bridge_relay_state{{channel=\"{channel}\"}} {}",
            u8::from(state)
        );
    }
    let _ = writeln!(
        out,
        "# HELP tower_bridge_alert_active Active threshold alerts."
    );
    let _ = writeln!(out, "# TYPE tower_bridge_alert_active gauge");
    let active_alerts = ctx.backend.active_alerts();
    let mut keys: Vec<(u8, Option<String>)> = device
        .sources()
        .iter()
        .map(|s| (s.channel, s.sensor_id.clone()))
        .collect();
    keys.extend(
        active_alerts
            .iter()
            .map(|a| (a.channel, a.sensor_id.clone())),
    );
    keys.sort_unstable();
    keys.dedup();
    for (channel, sensor_id) in keys {
        for m in Metric::ALL {
            for (bound, label) in [(Bound::Low, "low"), (Bound::High, "high")] {
                let active = active_alerts.iter().any(|a| {
                    a.metric == m
                        && a.channel == channel
                        && a.sensor_id == sensor_id
                        && a.bound == bound
                });
                let _ = writeln!(
                    out,
                    "tower_bridge_alert_active{{metric=\"{}\",channel=\"{channel}\"{},bound=\"{label}\"}} {}",
                    m.as_str(),
                    sensor_label(sensor_id.as_deref()),
                    u8::from(active)
                );
            }
        }
    }
    (
        [(
            header::CONTENT_TYPE,
            "text/plain; version=0.0.4; charset=utf-8",
        )],
        out,
    )
        .into_response()
}

async fn mcp_method_not_allowed(State(ctx): State<Ctx>) -> Response {
    if !ctx.backend.policy().mcp {
        return not_found().await.into_response();
    }
    (StatusCode::METHOD_NOT_ALLOWED, [(header::ALLOW, "POST")]).into_response()
}

/// Calls in one JSON-RPC batch.
const MAX_BATCH: usize = 32;

async fn mcp_post(
    State(ctx): State<Ctx>,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    if !ctx.backend.policy().mcp {
        return not_found().await.into_response();
    }
    let body = match body {
        Ok(b) => b,
        Err(e) => return HttpError::from(e).into_response(),
    };
    let msg: Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(e) => {
            let err = RpcError::new(mcp::PARSE_ERROR, format!("parse error: {e}"));
            return (
                StatusCode::BAD_REQUEST,
                Json(mcp::error_response(Value::Null, &err)),
            )
                .into_response();
        }
    };
    let server = ctx.mcp.clone();
    let header = |name: &str| {
        headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(String::from)
    };
    if let Value::Array(items) = msg {
        // JSON-RPC batch (legacy protocol versions). Bounded: every call may
        // wait for the bridge, and relay calls take at least 300 ms each.
        let invalid = |why: &str| {
            let err = RpcError::new(mcp::INVALID_REQUEST, why.to_string());
            (
                StatusCode::BAD_REQUEST,
                Json(mcp::error_response(Value::Null, &err)),
            )
                .into_response()
        };
        if items.is_empty() {
            return invalid("empty batch");
        }
        if items.len() > MAX_BATCH {
            return invalid("batch too long");
        }
        if let Some(Err(e)) = items
            .iter()
            .map(|m| mcp::validate_http_headers(m, header))
            .find(Result::is_err)
        {
            return (
                StatusCode::BAD_REQUEST,
                Json(mcp::error_response(Value::Null, &e)),
            )
                .into_response();
        }
        let replies = tokio::task::spawn_blocking(move || {
            items
                .iter()
                .filter_map(|m| server.handle(m).body)
                .collect::<Vec<_>>()
        })
        .await
        .unwrap_or_default();
        return if replies.is_empty() {
            StatusCode::ACCEPTED.into_response()
        } else {
            Json(Value::Array(replies)).into_response()
        };
    }
    if let Err(e) = mcp::validate_http_headers(&msg, header) {
        let id = msg.get("id").cloned().unwrap_or(Value::Null);
        return (StatusCode::BAD_REQUEST, Json(mcp::error_response(id, &e))).into_response();
    }
    let reply = match tokio::task::spawn_blocking(move || server.handle(&msg)).await {
        Ok(r) => r,
        Err(e) => {
            let err = RpcError::new(mcp::INTERNAL_ERROR, e.to_string());
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(mcp::error_response(Value::Null, &err)),
            )
                .into_response();
        }
    };
    let status = StatusCode::from_u16(reply.http_status).unwrap_or(StatusCode::OK);
    match reply.body {
        Some(body) => (status, Json(body)).into_response(),
        None => StatusCode::ACCEPTED.into_response(),
    }
}
