//! The port `sdo dev` holds. It forwards every request to the app instance
//! currently serving, injects the client into whole HTML documents, and
//! serves the client and its event stream under `/_sando/`, which survive
//! every restart because they live here rather than in the app.
//!
//! The app is asked for uncompressed responses, so a document can be read
//! and patched. Anything else, a Datastar stream above all, is passed through
//! as it arrives.

use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

use axum::Router;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use futures_util::{Stream, StreamExt as _, stream};
use http::header::{self, HeaderMap, HeaderValue};
use http::response::Parts;
use http::{Method, StatusCode, Uri};
use http_body_util::BodyExt as _;
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::{TokioExecutor, TokioIo};
use tokio::sync::{broadcast, watch};

use super::literal::{self, Patch};
use super::{Failure, page};

const CLIENT_JS: &str = include_str!("client.js");
/// idiomorph 0.8.0 (0BSD), from its npm package's `dist/idiomorph.esm.js`.
const IDIOMORPH_JS: &str = include_str!("idiomorph.js");

/// What every page is told on its event stream, whole each time: which
/// generation of the site it should show, whether a build is running, and
/// the failure standing, if any. A page that misses one hears the next.
#[derive(Default)]
struct Status {
    /// Bumped by every change a page might show.
    count: u64,
    building: bool,
    /// A build or the app failing, cleared by the next instance serving.
    failure: Option<Failure>,
    /// Publishing the assets failing, cleared by the next publish.
    assets: Option<Failure>,
    /// Sando.toml not loading, cleared when it next does: until then sdo
    /// goes on with the configuration it had.
    config: Option<Failure>,
}

/// The app being stopped before the instance that replaces it starts.
#[derive(Default)]
struct Swap {
    under_way: bool,
    /// How many there have been.
    count: u64,
}

/// An instance a request was sent to. The one after a swap can be given the
/// port of the one before it, so the address alone does not tell them apart.
#[derive(Clone, Copy, PartialEq)]
struct Upstream {
    addr: SocketAddr,
    swaps: u64,
}

/// What the proxy and the session share.
pub struct Shared {
    /// The instance serving, if any.
    upstream: RwLock<Option<SocketAddr>>,
    /// Requests that come during one wait for it to end.
    swap: watch::Sender<Swap>,
    /// Literal template edits applied to documents until the rebuild.
    patches: RwLock<Vec<Patch>>,
    status: Mutex<Status>,
    /// Each run of `sdo dev` starts its own, so a page left open from an
    /// earlier one never matches.
    nonce: String,
    /// Says only that the status changed; each stream reads it then.
    changes: broadcast::Sender<()>,
    client: Client<HttpConnector, Body>,
}

impl Shared {
    pub fn new() -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| format!("{:x}", d.as_millis()))
            .unwrap_or_default();
        Self {
            upstream: RwLock::new(None),
            swap: watch::Sender::default(),
            patches: RwLock::new(Vec::new()),
            status: Mutex::new(Status::default()),
            nonce,
            changes: broadcast::channel(16).0,
            client: Client::builder(TokioExecutor::new()).build_http(),
        }
    }

    fn status(&self) -> std::sync::MutexGuard<'_, Status> {
        self.status.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn generation(&self) -> String {
        format!("{}.{}", self.nonce, self.status().count)
    }

    fn event(&self) -> Event {
        let status = self.status();
        let failure = status
            .config
            .as_ref()
            .or(status.failure.as_ref())
            .or(status.assets.as_ref())
            .map(|f| serde_json::json!({ "title": f.title, "detail": f.detail }));
        let data = serde_json::json!({
            "generation": format!("{}.{}", self.nonce, status.count),
            "building": status.building,
            "failure": failure,
            "serving": self.upstream().is_some(),
        });
        Event::default().event("status").data(data.to_string())
    }

    fn update(&self, change: impl FnOnce(&mut Status)) {
        change(&mut self.status());
        let _ = self.changes.send(());
    }

    pub fn upstream(&self) -> Option<SocketAddr> {
        *self.upstream.read().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn set_upstream(&self, addr: Option<SocketAddr>) {
        *self
            .upstream
            .write()
            .unwrap_or_else(PoisonError::into_inner) = addr;
    }

    /// The app is being stopped for the instance that replaces it.
    pub fn swapping(&self) {
        self.swap.send_modify(|swap| {
            swap.under_way = true;
            swap.count += 1;
        });
        self.set_upstream(None);
        self.set_patches(Vec::new());
    }

    /// The instance serving, once a swap under way has ended.
    async fn settled(&self) -> Option<Upstream> {
        let mut swap = self.swap.subscribe();
        loop {
            let swaps = swap.wait_for(|swap| !swap.under_way).await.ok()?.count;
            let addr = self.upstream();
            // Another may have begun since.
            if self.swap.borrow().count == swaps {
                return addr.map(|addr| Upstream { addr, swaps });
            }
        }
    }

    /// Resolves once `upstream` is being stopped for the instance that
    /// replaces it.
    fn replaced(&self, upstream: Upstream) -> impl Future<Output = ()> + Send + use<> {
        let mut swap = self.swap.subscribe();
        async move {
            let _ = swap.wait_for(|swap| swap.count != upstream.swaps).await;
        }
    }

    /// Replaces the patches, saying whether they changed.
    pub fn set_patches(&self, patches: Vec<Patch>) -> bool {
        let mut current = self.patches.write().unwrap_or_else(PoisonError::into_inner);
        if *current == patches {
            return false;
        }
        *current = patches;
        true
    }

    pub fn building(&self) {
        self.update(|status| status.building = true);
    }

    /// A build found nothing to start.
    pub fn idle(&self) {
        self.update(|status| status.building = false);
    }

    pub fn assets_failed(&self, failure: Failure) {
        self.update(|status| status.assets = Some(failure));
    }

    pub fn config_failed(&self, failure: Failure) {
        self.update(|status| status.config = Some(failure));
    }

    pub fn config_read(&self) {
        if self.status().config.is_some() {
            self.update(|status| status.config = None);
        }
    }

    pub fn assets_published(&self) {
        if self.status().assets.is_some() {
            self.update(|status| status.assets = None);
        }
    }

    /// What the app serves has changed: every page fetches itself again.
    pub fn changed(&self) {
        self.update(|status| status.count += 1);
    }

    /// A new instance is serving: any failure is over.
    pub fn serving(&self) {
        self.update(|status| {
            status.count += 1;
            status.building = false;
            status.failure = None;
        });
        self.swap.send_modify(|swap| swap.under_way = false);
    }

    /// A build or the app failed. Whatever was serving still is.
    pub fn failed(&self, failure: Failure) {
        self.update(|status| {
            status.building = false;
            status.failure = Some(failure);
        });
        self.swap.send_modify(|swap| swap.under_way = false);
    }

    fn failing(&self) -> bool {
        let status = self.status();
        status.failure.is_some() || status.assets.is_some() || status.config.is_some()
    }
}

pub fn router(shared: Arc<Shared>) -> Router {
    Router::new()
        .route("/_sando/client.js", get(|| async { script(CLIENT_JS) }))
        .route(
            "/_sando/idiomorph.js",
            get(|| async { script(IDIOMORPH_JS) }),
        )
        .route("/_sando/events", get(events))
        .fallback(forward)
        .with_state(shared)
}

fn script(source: &'static str) -> Response {
    (
        [
            (header::CONTENT_TYPE, "text/javascript; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        source,
    )
        .into_response()
}

async fn events(
    State(shared): State<Arc<Shared>>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    // Subscribed before the status is read, so no change falls between.
    let receiver = shared.changes.subscribe();
    let first = shared.event();
    let rest = stream::unfold((receiver, shared), |(mut receiver, shared)| async move {
        match receiver.recv().await {
            // A page too slow to hear every change hears the latest.
            Ok(()) | Err(broadcast::error::RecvError::Lagged(_)) => {
                Some((Ok(shared.event()), (receiver, shared)))
            }
            Err(broadcast::error::RecvError::Closed) => None,
        }
    });
    Sse::new(stream::once(async { Ok(first) }).chain(rest)).keep_alive(KeepAlive::default())
}

/// Headers that describe one connection rather than the message, which a
/// proxy does not pass on.
const HOP_BY_HOP: [&str; 8] = [
    "connection",
    "keep-alive",
    "proxy-authenticate",
    "proxy-authorization",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
];

fn strip_hop_by_hop(headers: &mut HeaderMap) {
    // `Connection` names further headers that describe the connection.
    let named: Vec<String> = headers
        .get_all(header::CONNECTION)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .map(|token| token.trim().to_ascii_lowercase())
        .filter(|token| !token.is_empty())
        .collect();
    for name in named {
        headers.remove(name.as_str());
    }
    for name in HOP_BY_HOP {
        headers.remove(name);
    }
}

async fn forward(State(shared): State<Arc<Shared>>, request: Request) -> Response {
    let (mut parts, body) = request.into_parts();
    let path_and_query = parts
        .uri
        .path_and_query()
        .map_or("/", |p| p.as_str())
        .to_owned();
    let raw = path_and_query
        .strip_prefix(page::RAW)
        .filter(|rest| rest.starts_with('/'))
        .map(str::to_owned);
    let target = raw.clone().unwrap_or_else(|| path_and_query.clone());

    let Some(mut upstream) = shared.settled().await else {
        let (title, message) = if !shared.failing() {
            (
                "Starting",
                "sdo dev is building the app; this page reloads when it is ready.",
            )
        } else {
            (
                "The app is not running",
                "It failed to build or to start; the error is shown over this page and in the terminal. Saving a fix rebuilds it.",
            )
        };
        return status_page(&shared, page::Status::Down, title, message);
    };

    // An upgrade (a WebSocket) keeps the headers that ask for it, and the
    // connection is joined to the app's once both sides have switched.
    let upgrade = parts.headers.contains_key(header::UPGRADE);
    let downstream = if upgrade {
        parts.extensions.remove::<hyper::upgrade::OnUpgrade>()
    } else {
        None
    };
    if !upgrade {
        strip_hop_by_hop(&mut parts.headers);
    }
    // Uncompressed, so a document can be patched and the client injected.
    parts.headers.insert(
        header::ACCEPT_ENCODING,
        HeaderValue::from_static("identity"),
    );
    let datastar = parts.headers.contains_key("datastar-request");
    let head = parts.method == Method::HEAD;
    // A page a form's POST rendered cannot be fetched again by its URL.
    let from_form = !matches!(parts.method, Method::GET | Method::HEAD);
    let navigation = parts.method == Method::GET
        && parts
            .headers
            .get("sec-fetch-dest")
            .is_some_and(|dest| dest == "document");
    // A request with no body can be sent again, to the instance that has
    // replaced the one it reached as that one was stopped.
    let resendable = matches!(parts.method, Method::GET | Method::HEAD)
        && !parts.headers.contains_key(header::CONTENT_LENGTH)
        && !parts.headers.contains_key(header::TRANSFER_ENCODING)
        && !upgrade;
    let again = resendable.then(|| (parts.method.clone(), parts.headers.clone()));

    let Ok(uri) = format!("http://{}{target}", upstream.addr).parse::<Uri>() else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    parts.uri = uri;
    let documents = raw.is_none() && !datastar && !head;
    let mut answer = ask(&shared, Request::from_parts(parts, body), documents).await;
    if answer.is_err()
        && let Some((method, headers)) = again
        && let Some(now) = shared.settled().await.filter(|now| *now != upstream)
    {
        let Ok(uri) = format!("http://{}{target}", now.addr).parse::<Uri>() else {
            return StatusCode::BAD_REQUEST.into_response();
        };
        let mut request = Request::new(Body::empty());
        *request.method_mut() = method;
        *request.uri_mut() = uri;
        *request.headers_mut() = headers;
        upstream = now;
        answer = ask(&shared, request, documents).await;
    }
    let mut response = match answer {
        Ok(Answer::Other(response)) => response,
        Ok(Answer::Document(parts, bytes)) => return document(&shared, parts, bytes, from_form),
        Err(message) => {
            return status_page(
                &shared,
                page::Status::Unanswered,
                "The app did not answer",
                &message,
            );
        }
    };
    if let Some(downstream) = downstream
        && response.status() == StatusCode::SWITCHING_PROTOCOLS
    {
        let replaced = shared.replaced(upstream);
        let upstream = hyper::upgrade::on(&mut response);
        tokio::spawn(async move {
            if let (Ok(downstream), Ok(upstream)) = (downstream.await, upstream.await) {
                let (mut downstream, mut upstream) =
                    (TokioIo::new(downstream), TokioIo::new(upstream));
                tokio::select! {
                    _ = tokio::io::copy_bidirectional(&mut downstream, &mut upstream) => {}
                    () = replaced => {}
                }
            }
        });
        let (parts, _) = response.into_parts();
        return Response::from_parts(parts, Body::empty());
    }
    let (mut parts, body) = response.into_parts();
    strip_hop_by_hop(&mut parts.headers);

    if raw.is_some() {
        // Framed by the page below, which the app's own policy would refuse.
        parts.headers.remove(header::X_FRAME_OPTIONS);
        parts.headers.remove(header::CONTENT_SECURITY_POLICY);
        parts
            .headers
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        return Response::from_parts(parts, body);
    }

    let html = is_type(&parts.headers, "text/html");
    let attachment = parts
        .headers
        .get(header::CONTENT_DISPOSITION)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| {
            v.trim_start()
                .to_ascii_lowercase()
                .starts_with("attachment")
        });
    if navigation && !html && parts.status == StatusCode::OK && !attachment {
        let framed = page::frame(&target, &shared.generation());
        return (
            [
                (header::CONTENT_TYPE, "text/html; charset=utf-8"),
                (header::CACHE_CONTROL, "no-store"),
            ],
            framed,
        )
            .into_response();
    }

    if is_type(&parts.headers, "text/event-stream") {
        let body = until(body.into_data_stream(), shared.replaced(upstream));
        return Response::from_parts(parts, body);
    }
    Response::from_parts(parts, body)
}

fn is_type(headers: &HeaderMap, media_type: &str) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with(media_type))
}

/// What the app answered.
enum Answer {
    /// A document, all of it.
    Document(Parts, Vec<u8>),
    /// Anything else, which passes through as it arrives.
    Other(Response),
}

/// Sends the app a request and, where `documents`, reads a document to its
/// end: the client goes in it, and one that breaks off as its app is stopped
/// is still the next instance's to answer.
async fn ask(shared: &Shared, request: Request, documents: bool) -> Result<Answer, String> {
    let response = shared
        .client
        .request(request)
        .await
        .map_err(|error| format!("Forwarding to it failed: {error}"))?;
    if !documents || !is_type(response.headers(), "text/html") {
        return Ok(Answer::Other(response.map(Body::new)));
    }
    let unread = |error: hyper::Error| format!("Reading its response failed: {error}");
    let (parts, mut body) = response.into_parts();
    // Read only as much as it takes to tell a document from a fragment, so a
    // fragment streamed in parts passes through as it arrives.
    let mut read = Vec::new();
    while !decided(&read) {
        let Some(frame) = body.frame().await else {
            break;
        };
        if let Ok(data) = frame.map_err(unread)?.into_data() {
            read.extend_from_slice(&data);
        }
    }
    if !page::is_document(&read) {
        let first = stream::once(async move { Ok(bytes::Bytes::from(read)) });
        let body = Body::from_stream(first.chain(body.into_data_stream()));
        return Ok(Answer::Other(Response::from_parts(parts, body)));
    }
    let rest = body.collect().await.map_err(unread)?;
    read.extend_from_slice(&rest.to_bytes());
    Ok(Answer::Document(parts, read))
}

/// A document with the standing patches and the client in it.
fn document(shared: &Shared, mut parts: Parts, bytes: Vec<u8>, from_form: bool) -> Response {
    strip_hop_by_hop(&mut parts.headers);
    let text = match std::str::from_utf8(&bytes) {
        Ok(text) => text,
        Err(_) => return Response::from_parts(parts, Body::from(bytes)),
    };
    let patches = shared
        .patches
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    let patched = literal::apply(text, &patches);
    let injected = page::inject(&patched, &shared.generation(), from_form);
    parts.headers.remove(header::CONTENT_LENGTH);
    parts.headers.remove(header::ETAG);
    parts.headers.remove(header::LAST_MODIFIED);
    parts
        .headers
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Response::from_parts(parts, Body::from(injected))
}

/// An event stream until the app that sends it is `replaced`, and then an
/// error, on which the page asks again as it does when an app is gone. An app
/// that stops gracefully waits for its streams to close, and the next instance
/// waits for it.
fn until<E>(
    events: impl Stream<Item = Result<bytes::Bytes, E>> + Send + Unpin + 'static,
    replaced: impl Future<Output = ()> + Send + 'static,
) -> Body
where
    E: std::error::Error + Send + Sync + 'static,
{
    let open = Some((events, Box::pin(replaced)));
    Body::from_stream(stream::unfold(open, |open| async move {
        let (mut events, mut replaced) = open?;
        tokio::select! {
            event = events.next() => {
                Some((event?.map_err(axum::Error::new), Some((events, replaced))))
            }
            () = &mut replaced => {
                let gone = std::io::Error::other("the app is being replaced");
                Some((Err(axum::Error::new(gone)), None))
            }
        }
    }))
}

/// Whether enough of a body has arrived for [`page::is_document`] to answer.
fn decided(start: &[u8]) -> bool {
    page::classify(start).is_some()
}

fn status_page(shared: &Shared, kind: page::Status, title: &str, message: &str) -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        page::status(kind, title, message, &shared.generation()),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::response::Html;
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    use tokio::net::{TcpListener, TcpStream};

    /// An app that switches any request to a protocol that echoes five bytes.
    async fn echoing_app() -> SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("binding the app");
        let addr = listener.local_addr().expect("the app's address");
        let app = Router::new().fallback(|mut request: Request| async move {
            let switched = hyper::upgrade::on(&mut request);
            tokio::spawn(async move {
                if let Ok(io) = switched.await {
                    let mut io = TokioIo::new(io);
                    let mut bytes = [0; 5];
                    if io.read_exact(&mut bytes).await.is_ok() {
                        let _ = io.write_all(&bytes).await;
                    }
                }
            });
            (
                StatusCode::SWITCHING_PROTOCOLS,
                [(header::CONNECTION, "upgrade"), (header::UPGRADE, "echo")],
            )
                .into_response()
        });
        tokio::spawn(async move { axum::serve(listener, app).await });
        addr
    }

    #[test]
    fn a_body_is_read_only_until_a_document_can_be_told_from_a_fragment() {
        assert!(!decided(b""));
        assert!(!decided(b"\n  <!doc"), "too little to tell");
        assert!(decided(b"\n  <!doctype html>"));
        assert!(decided(b"<div id=\"feed\">"), "a fragment");
        assert!(decided(b"data"), "not markup at all");
    }

    #[tokio::test]
    async fn an_upgrade_is_joined_to_the_apps_connection() {
        let shared = Arc::new(Shared::new());
        shared.set_upstream(Some(echoing_app().await));
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("binding the proxy");
        let proxy = listener.local_addr().expect("the proxy's address");
        tokio::spawn(async move { axum::serve(listener, router(shared)).await });

        let mut stream = TcpStream::connect(proxy).await.expect("connecting");
        stream
            .write_all(
                b"GET /ws HTTP/1.1\r\nHost: x\r\nConnection: upgrade\r\nUpgrade: echo\r\n\r\n",
            )
            .await
            .expect("asking to upgrade");
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            let mut byte = [0; 1];
            stream
                .read_exact(&mut byte)
                .await
                .expect("reading the answer");
            head.push(byte[0]);
        }
        let head = String::from_utf8_lossy(&head);
        assert!(head.starts_with("HTTP/1.1 101"), "{head}");
        stream.write_all(b"hello").await.expect("writing through");
        let mut echoed = [0; 5];
        stream.read_exact(&mut echoed).await.expect("reading back");
        assert_eq!(&echoed, b"hello");
    }

    #[tokio::test]
    async fn a_page_cut_short_by_a_swap_is_asked_of_the_next_instance() {
        let bind = async || {
            let listener = TcpListener::bind("127.0.0.1:0").await.expect("binding");
            let addr = listener.local_addr().expect("its address");
            (listener, addr)
        };
        let ((stopped, first), (listener, next)) = (bind().await, bind().await);
        let app = Router::new().fallback(|| async { Html("<!doctype html><p>after</p>") });
        tokio::spawn(async move { axum::serve(listener, app).await });
        let shared = Arc::new(Shared::new());
        shared.set_upstream(Some(first));
        let (listener, proxy) = bind().await;
        let app = router(Arc::clone(&shared));
        tokio::spawn(async move { axum::serve(listener, app).await });

        let mut stream = TcpStream::connect(proxy).await.expect("connecting");
        stream
            .write_all(b"GET / HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n")
            .await
            .expect("asking for the page");
        let (mut app, _) = stopped.accept().await.expect("the request");
        let mut asked = Vec::new();
        // All of it, or closing the connection would throw the answer away.
        while !asked.ends_with(b"\r\n\r\n") {
            asked.push(app.read_u8().await.expect("reading the request"));
        }
        app.write_all(
            b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 99\r\n\r\n<!doctype html><p>be",
        )
        .await
        .expect("answering in part");
        shared.swapping();
        drop(app);
        shared.set_upstream(Some(next));
        shared.serving();

        let mut answer = String::new();
        stream
            .read_to_string(&mut answer)
            .await
            .expect("reading the answer");
        assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
        assert!(answer.contains("<p>after</p>"), "{answer}");
    }
}
