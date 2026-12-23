use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::extract::{RawQuery, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use futures_util::FutureExt;
use tokio::net::TcpListener;
use tokio::sync::oneshot;

use super::Secret;

pub const CALLBACK_PATH: &str = "/callback";
const FLUSH: Duration = Duration::from_secs(5);

#[derive(Debug)]
pub enum Answer {
    Code { code: Secret, issuer: Option<String> },
    Refused { error: String, description: Option<String>, issuer: Option<String> },
}

struct Waiting {
    host: String,
    state: Secret,
    answer: Mutex<Option<oneshot::Sender<Answer>>>,
}

/// One sign-in's listener on 127.0.0.1. Dropping it closes the port.
pub struct Callback {
    pub redirect_uri: String,
    answer: oneshot::Receiver<Answer>,
    _stop: oneshot::Sender<()>,
}

impl Callback {
    pub async fn bind(port: Option<u16>, state: Secret) -> Result<Callback, String> {
        let listener = TcpListener::bind(("127.0.0.1", port.unwrap_or(0))).await.map_err(|e| match port {
            Some(p) => format!("cannot listen on 127.0.0.1:{p} (http.oauth.callback_port): {}", e.kind()),
            None => format!("cannot listen on 127.0.0.1: {}", e.kind()),
        })?;
        let addr = listener.local_addr().map_err(|e| format!("cannot listen on 127.0.0.1: {}", e.kind()))?;
        let (tx, answer) = oneshot::channel();
        let (stop, stopped) = oneshot::channel::<()>();
        let waiting = Arc::new(Waiting { host: addr.to_string(), state, answer: Mutex::new(Some(tx)) });
        let routes = Router::new().route(CALLBACK_PATH, get(receive)).with_state(waiting);
        let stopped = stopped.shared();
        let graceful = stopped.clone();
        tokio::spawn(async move {
            let serve = axum::serve(listener, routes).with_graceful_shutdown(async move {
                let _ = graceful.await;
            });
            tokio::select! {
                _ = serve => {}
                _ = async { let _ = stopped.await; tokio::time::sleep(FLUSH).await } => {}
            }
        });
        Ok(Callback { redirect_uri: format!("http://{addr}{CALLBACK_PATH}"), answer, _stop: stop })
    }

    pub async fn answer(&mut self) -> Result<Answer, String> {
        (&mut self.answer).await.map_err(|_| "the callback listener stopped".to_string())
    }
}

fn page(status: StatusCode, text: &str) -> Response {
    let body = format!(
        "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><title>Inspan sign-in</title><p>{text}</p></html>"
    );
    let headers = [
        (header::CONTENT_TYPE, "text/html; charset=utf-8"),
        (header::CACHE_CONTROL, "no-store"),
        (header::REFERRER_POLICY, "no-referrer"),
        (header::CONTENT_SECURITY_POLICY, "default-src 'none'; frame-ancestors 'none'"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
    ];
    (status, headers, body).into_response()
}

fn matches(given: &str, expected: &Secret) -> bool {
    let digest = |s: &str| ring::digest::digest(&ring::digest::SHA256, s.as_bytes());
    digest(given).as_ref() == digest(expected.expose()).as_ref()
}

fn parse(raw: &str, state: &Secret) -> Option<Answer> {
    let url = reqwest::Url::parse(&format!("http://127.0.0.1/?{raw}")).ok()?;
    let one = |name: &str| {
        let mut all = url.query_pairs().filter(|(k, _)| k == name).map(|(_, v)| v.into_owned());
        let first = all.next();
        if all.next().is_some() { Err(()) } else { Ok(first) }
    };
    if !matches(&one("state").ok()??, state) {
        return None;
    }
    let issuer = one("iss").ok()?;
    match (one("code").ok()?, one("error").ok()?) {
        (Some(code), None) if !code.is_empty() => Some(Answer::Code { code: Secret::new(code), issuer }),
        (None, Some(error)) => Some(Answer::Refused { error, description: one("error_description").ok()?, issuer }),
        _ => None,
    }
}

/// A request without this sign-in's `state` changes nothing, so a page in the browser can neither finish nor cancel it.
async fn receive(State(waiting): State<Arc<Waiting>>, headers: HeaderMap, RawQuery(query): RawQuery) -> Response {
    let host = headers.get(header::HOST).and_then(|h| h.to_str().ok());
    let answer = (host == Some(waiting.host.as_str()))
        .then(|| parse(query.as_deref().unwrap_or_default(), &waiting.state))
        .flatten();
    let Some(answer) = answer else {
        return page(StatusCode::BAD_REQUEST, "This request does not belong to the sign-in Inspan is waiting for.");
    };
    let sender = waiting.answer.lock().unwrap_or_else(|e| e.into_inner()).take();
    match sender.map(|tx| tx.send(answer)) {
        Some(Ok(())) => page(StatusCode::OK, "Inspan has the answer. Go back to the terminal to see the result."),
        _ => page(StatusCode::CONFLICT, "This sign-in is already over."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_answer_with_the_right_state_counts() {
        let state = Secret::new("the-state".into());
        let code = parse("code=abc&state=the-state&iss=https%3A%2F%2Fa.example", &state);
        assert!(
            matches!(&code, Some(Answer::Code { code, issuer }) if code.expose() == "abc" && issuer.as_deref() == Some("https://a.example"))
        );
        let refused = parse("error=access_denied&state=the-state", &state);
        assert!(matches!(&refused, Some(Answer::Refused { error, .. }) if error == "access_denied"));
        for bad in [
            "",
            "code=abc",
            "code=abc&state=other",
            "error=access_denied",
            "error=access_denied&state=other",
            "code=&state=the-state",
            "code=a&code=b&state=the-state",
            "code=a&state=other&state=the-state",
            "code=a&error=b&state=the-state",
            "code=a&iss=x&iss=y&state=the-state",
        ] {
            assert!(parse(bad, &state).is_none(), "{bad}");
        }
    }
}
