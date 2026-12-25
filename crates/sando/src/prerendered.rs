//! The pages that `sdo build` drew ahead, served in front of the app.

use std::future::{Future, ready};
use std::pin::Pin;
use std::task::{Context, Poll};

use http::{HeaderName, HeaderValue, Method, Request, Response};
use tower_layer::Layer;
use tower_service::Service;

use crate::Prerendered;
use crate::manifest::PRERENDER;

/// A layer that answers for the pages the program carries, and leaves every
/// other request to the app:
///
/// ```ignore
/// sando::include_config!();
///
/// let app = router.layer(sando::prerendered(PRERENDERED));
/// ```
///
/// `sdo build` draws them for a binary, with `[prerender] enabled = true` in
/// `Sando.toml`. In any other build there are none, and this does nothing. A
/// Worker has none either, since Cloudflare serves its pages before it is asked.
///
/// A page is answered with the headers that the app gave it, all of its layers
/// included. So a layer that sets a header again is no matter wherever it is,
/// and one that only watches, compresses or refuses goes around this one. An
/// app at a path of its site has this around what puts it there, since a page
/// is known by the whole of its path.
///
/// A search is left to the app, for it may have another answer. So is what
/// `sdo build` asks for, which would be told what it was told before.
pub fn prerendered(pages: &'static [Prerendered]) -> PrerenderedLayer {
    PrerenderedLayer(pages)
}

/// The layer that [`prerendered`] makes.
#[derive(Debug, Clone, Copy)]
pub struct PrerenderedLayer(&'static [Prerendered]);

impl<S> Layer<S> for PrerenderedLayer {
    type Service = PrerenderedService<S>;

    fn layer(&self, app: S) -> Self::Service {
        PrerenderedService { pages: self.0, app }
    }
}

/// An app with its prerendered pages in front of it.
#[derive(Debug, Clone, Copy)]
pub struct PrerenderedService<S> {
    pages: &'static [Prerendered],
    app: S,
}

impl<S> PrerenderedService<S> {
    fn page<B>(&self, request: &Request<B>) -> Option<&'static Prerendered> {
        let is_read = matches!(request.method(), &Method::GET | &Method::HEAD);
        let is_asked_of_the_app = request.headers().contains_key(PRERENDER);
        if !is_read || is_asked_of_the_app || request.uri().query().is_some() {
            return None;
        }
        let path = request.uri().path();
        let found = self.pages.binary_search_by(|page| page.path.cmp(path));
        Some(&self.pages[found.ok()?])
    }
}

impl<S, A, B> Service<Request<A>> for PrerenderedService<S>
where
    S: Service<Request<A>, Response = Response<B>>,
    S::Future: Send + 'static,
    S::Error: Send + 'static,
    B: From<&'static [u8]> + Send + 'static,
{
    type Response = Response<B>;
    type Error = S::Error;
    type Future = Pin<Box<dyn Future<Output = Result<Response<B>, S::Error>> + Send>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), S::Error>> {
        self.app.poll_ready(cx)
    }

    fn call(&mut self, request: Request<A>) -> Self::Future {
        let Some(page) = self.page(&request) else {
            return Box::pin(self.app.call(request));
        };
        let mut response = Response::new(B::from(page.body));
        for &(name, value) in page.headers {
            let (name, value) = (
                HeaderName::from_static(name),
                HeaderValue::from_static(value),
            );
            response.headers_mut().append(name, value);
        }
        Box::pin(ready(Ok(response)))
    }
}

#[cfg(test)]
mod tests {
    use std::convert::Infallible;
    use std::future::Ready;

    use bytes::Bytes;
    use http_body_util::{BodyExt as _, Full};

    use super::*;

    const PAGES: &[Prerendered] = &[
        Prerendered {
            path: "/",
            headers: &[("content-type", "text/html"), ("x-page", "/")],
            body: b"home, drawn ahead",
        },
        Prerendered {
            path: "/about",
            headers: &[],
            body: b"about, drawn ahead",
        },
    ];

    #[derive(Clone)]
    struct App;

    impl Service<Request<()>> for App {
        type Response = Response<Full<Bytes>>;
        type Error = Infallible;
        type Future = Ready<Result<Self::Response, Infallible>>;

        fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<Result<(), Infallible>> {
            Poll::Ready(Ok(()))
        }

        fn call(&mut self, _: Request<()>) -> Self::Future {
            ready(Ok(Response::new("the app's".into())))
        }
    }

    async fn ask(method: &str, uri: &str, header: Option<&str>) -> Response<Full<Bytes>> {
        let mut request = Request::builder().method(method).uri(uri);
        if let Some(name) = header {
            request = request.header(name, "true");
        }
        let request = request.body(()).expect("a request");
        let mut app = prerendered(PAGES).layer(App);
        app.call(request).await.expect("it cannot fail")
    }

    async fn body(response: Response<Full<Bytes>>) -> Bytes {
        let body = response.into_body().collect().await;
        body.expect("it cannot fail").to_bytes()
    }

    #[tokio::test]
    async fn a_page_is_answered_as_the_app_did() {
        let home = ask("GET", "/", None).await;
        assert_eq!(home.headers()["content-type"], "text/html");
        assert_eq!(home.headers()["x-page"], "/");
        assert_eq!(body(home).await, "home, drawn ahead");
        let about = ask("GET", "/about", Some("datastar-request")).await;
        assert_eq!(body(about).await, "about, drawn ahead");
    }

    #[tokio::test]
    async fn anything_else_is_left_to_the_app() {
        for (method, uri, header) in [
            ("GET", "/about/", None),
            ("GET", "/other", None),
            ("GET", "/about?page=2", None),
            ("POST", "/about", None),
            ("GET", "/about", Some(PRERENDER)),
        ] {
            let response = ask(method, uri, header).await;
            assert_eq!(body(response).await, "the app's", "{method} {uri}");
        }
    }
}
