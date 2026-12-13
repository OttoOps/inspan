use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use inspan::app::App;
use inspan::clock::FakeClock;
use inspan::config::Config;
use inspan::fake::{FakeT3, thread};
use inspan::server::{self, Grace};
use inspan::store::Store;
use inspan::upstream::fake::{FakeConnector, FakeUpstream, tool};
use inspan::upstream::{ToolDef, UpstreamManager};
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;

use crate::common::*;

#[derive(Clone, Default)]
struct Logs(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Logs {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Logs {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
    }
}

fn stuck_tools() -> Vec<ToolDef> {
    vec![tool("noop", "Does nothing.", json!({"type": "object"}))]
}

fn app_with_stuck_upstream(dir: &tempfile::TempDir) -> (Arc<App>, Arc<FakeUpstream>) {
    let config = Config::from_value(json!({"upstreams": [
        {"name": "stuck", "transport": "http", "http": {"url": "http://127.0.0.1:9/mcp"}}
    ]}))
    .unwrap();
    let connector = FakeConnector::new();
    let stuck = FakeUpstream::new("stuck", stuck_tools());
    stuck.set_shutdown_delay(Duration::from_secs(3600));
    connector.add(stuck.clone());
    let manager = Arc::new(UpstreamManager::with_connector(config.upstreams.clone(), connector));
    let t3 = Arc::new(FakeT3::with_tools(Vec::new()));
    t3.put(thread(WORKER, "idle", T0));
    let store = Arc::new(Store::open(dir.path()).unwrap());
    (App::with_upstreams(config, store, t3, Arc::new(FakeClock::at(T0)), manager), stuck)
}

fn capture() -> (Logs, tracing::subscriber::DefaultGuard) {
    let logs = Logs::default();
    let writer = logs.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(move || writer.clone())
        .with_ansi(false)
        .with_max_level(tracing::Level::INFO)
        .finish();
    (logs, tracing::subscriber::set_default(subscriber))
}

fn assert_in_order(text: &str, phases: &[&str]) {
    let mut from = 0;
    for phase in phases {
        let Some(at) = text[from..].find(phase) else {
            panic!("missing {phase:?} after byte {from} in the shutdown log:\n{text}");
        };
        from += at;
    }
}

struct Running {
    addr: std::net::SocketAddr,
    stop: tokio::sync::oneshot::Sender<()>,
    served: tokio::task::JoinHandle<std::io::Result<()>>,
}

async fn start(app: &Arc<App>, grace: Grace) -> Running {
    let (listener, addr) = server::bind(0).await.unwrap();
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let served = tokio::spawn(server::run(
        app.clone(),
        listener,
        async move {
            let _ = stopped.await;
        },
        grace,
    ));
    Running { addr, stop, served }
}

impl Running {
    async fn stop_within(self, limit: Duration) -> Duration {
        let started = Instant::now();
        self.stop.send(()).unwrap();
        tokio::time::timeout(Duration::from_secs(5), self.served)
            .await
            .expect("serve outlived its deadline")
            .unwrap()
            .unwrap();
        let took = started.elapsed();
        assert!(took < limit, "serve took {took:?} to stop");
        took
    }
}

#[tokio::test]
async fn a_running_call_and_a_board_stream_do_not_keep_serve_past_its_deadline() {
    let (logs, _logging) = capture();
    let dir = tempfile::tempdir().unwrap();
    let (app, upstream) = app_with_stuck_upstream(&dir);
    upstream.set_shutdown_delay(Duration::ZERO);
    assert_eq!(app.upstreams.tools().await, vec![("stuck".to_string(), stuck_tools())]);
    let grace =
        Grace { drain: Duration::from_millis(300), close: Duration::from_millis(700), upstreams: Duration::ZERO };
    let running = start(&app, grace).await;
    let addr = running.addr;
    let http = reqwest::Client::builder().no_proxy().build().unwrap();

    let board = http.get(format!("http://{addr}/api/events")).send().await.unwrap();
    assert_eq!(board.status(), 200);
    let mut board = board.bytes_stream();
    let first = board.next().await.unwrap().unwrap();
    assert!(String::from_utf8_lossy(&first).contains("event: state"), "{first:?}");

    let long_call = http
        .post(format!("http://{addr}/mcp"))
        .json(&json!({"jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": {
            "name": "execute",
            "arguments": {"code": "async () => (await t3.call('sleep', { ms: 4000 })).ms"}
        }}))
        .send();
    let long_call = tokio::spawn(long_call);
    for _ in 0..100 {
        if app.drain.in_flight() == 1 || long_call.is_finished() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    if long_call.is_finished() {
        let r: Value = long_call.await.unwrap().unwrap().json().await.unwrap();
        panic!("the long call ended early: {r}");
    }
    assert_eq!(app.drain.in_flight(), 1);

    let stopping = running.stop_within(Duration::from_secs(2));
    let board_ended = async {
        tokio::time::timeout(Duration::from_secs(2), async {
            while let Some(chunk) = board.next().await {
                if chunk.is_err() {
                    break;
                }
            }
        })
        .await
    };
    let (_, board_ended) = tokio::join!(stopping, board_ended);
    assert!(board_ended.is_ok(), "the board's event stream stayed open after stopping");
    assert_eq!(upstream.shutdowns(), 1);
    assert!(http.get(format!("http://{addr}/healthz")).send().await.is_err());
    long_call.abort();

    assert_in_order(
        &logs.text(),
        &[
            "shutting down",
            "still serving the board until the tool calls in flight finish",
            "shutdown: tool calls still running at the drain deadline",
            "shutdown: closing HTTP connections",
            "shutdown: HTTP connections still open at the close deadline",
            "POST /mcp",
            "shutdown: upstream shutdown finished",
            "shutdown: upstreams finished",
        ],
    );
}

#[tokio::test]
async fn a_half_sent_request_alone_does_not_keep_serve_past_its_deadline() {
    let (logs, _logging) = capture();
    let dir = tempfile::tempdir().unwrap();
    let (app, upstream) = app_with_stuck_upstream(&dir);
    upstream.set_shutdown_delay(Duration::from_millis(200));
    assert_eq!(app.upstreams.tools().await, vec![("stuck".to_string(), stuck_tools())]);
    let grace = Grace {
        drain: Duration::from_millis(300),
        close: Duration::from_millis(300),
        upstreams: Duration::from_millis(800),
    };
    let running = start(&app, grace).await;
    let mut half_sent = tokio::net::TcpStream::connect(running.addr).await.unwrap();
    half_sent.write_all(b"GET /healthz HTTP/1.1\r\nHost: 127.0.0.1\r\n").await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    running.stop_within(Duration::from_secs(2)).await;
    drop(half_sent);
    assert_eq!(upstream.shutdowns(), 1);

    let text = logs.text();
    assert_in_order(
        &text,
        &[
            "shutting down",
            "shutdown: tool calls drained",
            "shutdown: closing HTTP connections",
            "shutdown: HTTP connections still open at the close deadline",
            "requests=[]",
            "shutdown: upstream shutdown finished",
            "shutdown: upstreams finished",
        ],
    );
    assert!(!text.contains("upstreams still closing"), "{text}");
}

#[tokio::test]
async fn a_stuck_upstream_does_not_keep_serve_past_its_deadline() {
    let (logs, _logging) = capture();
    let dir = tempfile::tempdir().unwrap();
    let (app, stuck) = app_with_stuck_upstream(&dir);
    assert_eq!(app.upstreams.tools().await, vec![("stuck".to_string(), stuck_tools())]);
    let grace = Grace {
        drain: Duration::from_millis(300),
        close: Duration::from_millis(300),
        upstreams: Duration::from_millis(300),
    };
    start(&app, grace).await.stop_within(Duration::from_secs(2)).await;
    assert_eq!(stuck.shutdowns(), 1);
    let text = logs.text();
    assert_in_order(
        &text,
        &[
            "shutting down",
            "shutdown: tool calls drained",
            "shutdown: HTTP server closed",
            "shutdown: upstreams still closing at the deadline",
            "stuck",
        ],
    );
    assert!(!text.contains("upstream shutdown finished"), "{text}");
}

#[tokio::test]
async fn a_quiet_server_logs_each_phase_and_stops_at_once() {
    let (logs, _logging) = capture();
    let dir = tempfile::tempdir().unwrap();
    let (app, upstream) = app_with_stuck_upstream(&dir);
    upstream.set_shutdown_delay(Duration::ZERO);
    assert_eq!(app.upstreams.tools().await, vec![("stuck".to_string(), stuck_tools())]);
    let running = start(&app, Grace::default()).await;
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    let health: Value =
        http.get(format!("http://{}/healthz", running.addr)).send().await.unwrap().json().await.unwrap();
    assert_eq!(health["runs"]["draining"], false, "{health}");
    running.stop_within(Duration::from_secs(1)).await;
    assert_eq!(upstream.shutdowns(), 1);

    let text = logs.text();
    assert_in_order(
        &text,
        &[
            "shutting down",
            "shutdown: tool calls drained",
            "shutdown: closing HTTP connections",
            "shutdown: HTTP server closed",
            "shutdown: upstream shutdown finished",
            "shutdown: upstreams finished",
        ],
    );
    assert!(!text.contains("still open"), "{text}");
}
