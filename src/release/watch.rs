use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Result, bail, ensure};
use tokio::sync::mpsc;
use tokio::time::{Instant, sleep, sleep_until, timeout};

use super::{
    Checked, RELEASES, SERVICE_EVERY, Version, check_disabled, latest, read_own_cache, releases_url, write_cache,
};
use crate::wf::Wf;

const STREAM: &str = "https://inspan-release.x8mzpth1zawyt.us-west-2.cs.amazonlightsail.com/releases/json";
const SILENCE: Duration = Duration::from_secs(90);
const MIN_GAP: Duration = Duration::from_secs(5);

pub fn spawn(wf: Arc<Wf>, dir: PathBuf) {
    wf.auto_update_seen(wf.config().auto_update);
    if check_disabled(true) {
        return;
    }
    let Ok(releases) = releases_url() else { return };
    let stream = (releases == RELEASES).then_some(STREAM);
    tokio::spawn(async move { follow(&wf, &dir, &releases, stream).await });
}

pub(crate) async fn follow(wf: &Wf, dir: &Path, releases: &str, stream: Option<&str>) {
    tokio::join!(watch(wf, dir, releases, stream), wf.install_releases(), wf.offer_auto_updates());
}

async fn watch(wf: &Wf, dir: &Path, releases: &str, stream: Option<&str>) {
    let mut config = wf.config_changes();
    let mut seeded = false;
    loop {
        let Ok(push) = config.wait_for(|c| c.update_check).await.map(|c| c.update_push) else { return };
        if !seeded {
            if let Some(version) = read_own_cache(dir).and_then(|c| c.version()) {
                wf.set_release(version);
            }
            seeded = true;
        }
        tokio::select! {
            biased;
            changed = config.wait_for(|c| !c.update_check || c.update_push != push) => {
                if changed.is_err() { return; }
            }
            () = run(wf, dir, releases, stream.filter(|_| push)) => return,
        }
    }
}

#[derive(Debug, PartialEq)]
enum Event {
    Open,
    Published,
    Offline,
}

async fn run(wf: &Wf, dir: &Path, releases: &str, stream: Option<&str>) {
    let (tx, mut rx) = mpsc::channel(1);
    let mut online = false;
    let mut due = Instant::now() + MIN_GAP;
    let mut earliest = Instant::now();
    let mut retry = Duration::from_secs(30);
    let mut pending = true;
    let mut announced = None;
    let listen = listen(stream, tx);
    tokio::pin!(listen);
    loop {
        let published = tokio::select! {
            () = &mut listen => return,
            () = wf.release_refresh.notified() => false,
            () = sleep_until(due), if pending || !online => false,
            event = rx.recv() => match event {
                Some(Event::Offline) => {
                    online = false;
                    continue;
                }
                Some(Event::Open) => {
                    online = true;
                    false
                }
                Some(Event::Published) => true,
                None => return,
            }
        };
        sleep_until(earliest).await;
        match latest(releases).await {
            Ok(v) => {
                let unchanged = wf.release.lock().unwrap().as_ref() == Some(&v);
                if let Err(e) = write_cache(dir, &Checked::now(&v)) {
                    tracing::debug!("update check cache: {e:#}");
                }
                if v > Version::current() && announced.as_ref() != Some(&v) {
                    announced = Some(v.clone());
                    tracing::info!(latest = %v, "a newer inspan release is out; run `inspan update`");
                }
                wf.release_found(v);
                retry = Duration::from_secs(30);
                pending = published && unchanged;
                due = Instant::now() + if pending { retry } else { SERVICE_EVERY };
            }
            Err(e) => {
                tracing::debug!("update check: {e:#}");
                pending = true;
                due = Instant::now() + retry;
                retry = (retry * 2).min(SERVICE_EVERY);
            }
        }
        earliest = Instant::now() + MIN_GAP;
    }
}

async fn listen(stream: Option<&str>, tx: mpsc::Sender<Event>) {
    let Some(url) = stream else { return std::future::pending().await };
    let mut delay = MIN_GAP;
    loop {
        let started = Instant::now();
        if let Err(e) = subscribe(url, &tx).await {
            tracing::debug!("release stream: {e:#}");
        }
        if tx.send(Event::Offline).await.is_err() {
            return;
        }
        if started.elapsed() > SILENCE {
            delay = MIN_GAP;
        }
        let mut jitter = [0];
        let _ = getrandom::fill(&mut jitter);
        sleep(delay + Duration::from_millis(u64::from(jitter[0]) * 10)).await;
        delay = (delay * 2).min(Duration::from_secs(300));
    }
}

async fn subscribe(url: &str, tx: &mpsc::Sender<Event>) -> Result<()> {
    let client = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).build()?;
    let mut response = timeout(super::CHECK_DEADLINE, client.get(url).send()).await??;
    ensure!(response.status() == reqwest::StatusCode::OK, "unexpected stream status {}", response.status());
    let mut line = Vec::new();
    let mut opened = false;
    let mut deadline = Instant::now() + SILENCE;
    while let Some(chunk) = tokio::time::timeout_at(deadline, response.chunk()).await?? {
        for part in chunk.split_inclusive(|&b| b == b'\n') {
            ensure!(line.len() + part.len() <= 4096, "oversized release event");
            line.extend_from_slice(part);
            if !part.ends_with(b"\n") {
                continue;
            }
            let record: serde_json::Value = serde_json::from_slice(&line)?;
            ensure!(record["topic"] == "releases", "unexpected release topic");
            match record["event"].as_str() {
                Some("open") if !opened => {
                    opened = true;
                    tx.send(Event::Open).await?;
                }
                Some("message") if opened => tx.send(Event::Published).await?,
                Some("keepalive") if opened => {}
                _ => bail!("unexpected release event"),
            }
            line.clear();
            deadline = Instant::now() + SILENCE;
        }
    }
    bail!("release stream closed")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use axum::{Router, body::Body, response::Redirect, routing::get};
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn a_push_rechecks_the_source_and_refreshes_an_existing_offer() {
        let wf = Wf::new(
            Arc::new(crate::store::Store::open_memory().unwrap()),
            Arc::new(crate::fake::FakeT3::default()),
            Arc::new(crate::clock::FakeClock::at("2026-04-12T10:00:00Z")),
            Arc::new(Config::default()),
            Arc::new(crate::fake::FakeRemotes::default()),
            Arc::new(crate::fake::FakeGitHub::default()),
            Arc::new(crate::fake::FakeGitLab::default()),
            Arc::new(crate::upstream::UpstreamManager::empty()),
        );
        let dir = tempfile::tempdir().unwrap();
        let (events, _) = tokio::sync::broadcast::channel::<&'static str>(8);
        let topic = events.clone();
        let calls = Arc::new(AtomicUsize::new(0));
        let answers = calls.clone();
        let server = Router::new()
            .route(
                "/latest",
                get(move || {
                    let n = answers.fetch_add(1, SeqCst);
                    async move { Redirect::temporary(&format!("/tag/v99.0.{n}")) }
                }),
            )
            .route(
                "/events",
                get(move || {
                    let rx = topic.subscribe();
                    topic.send("{\"topic\":\"releases\",\"event\":\"open\"}\n").unwrap();
                    async move {
                        Body::from_stream(futures_util::stream::unfold(rx, |mut rx| async move {
                            let part = rx.recv().await.ok()?;
                            Some((Ok::<_, std::io::Error>(part), rx))
                        }))
                    }
                }),
            );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let releases = format!("http://{}", listener.local_addr().unwrap());
        let stream = format!("{releases}/events");
        let host = tokio::spawn(async move { axum::serve(listener, server).await.unwrap() });
        let mut changes = wf.subscribe();
        let check = watch(&wf, dir.path(), &releases, Some(&stream));
        let exercise = async {
            changes.recv().await.unwrap();
            assert_eq!(wf.update_view()["latest"], "99.0.0");
            events.send("{\"topic\":\"releases\",\"event\":\"keepalive\"}\n{\"topic\":\"releases\",\"ev").unwrap();
            events.send("ent\":\"message\",\"message\":\"v999.0.0\"}\n").unwrap();
            changes.recv().await.unwrap();
            assert_eq!(wf.update_view()["latest"], "99.0.1");
            assert_eq!(wf.update_view()["notes"], format!("{}/tag/v99.0.1", releases_url().unwrap()));
            assert_eq!(read_own_cache(dir.path()).unwrap().latest, "99.0.1");
            wf.release_refresh.notify_one();
            changes.recv().await.unwrap();
            assert_eq!(wf.update_view()["latest"], "99.0.2");
            wf.config.send_replace(Arc::new(Config { update_check: false, ..Config::default() }));
            while events.receiver_count() != 0 {
                tokio::task::yield_now().await;
            }
            assert!(wf.update_view().is_null());
            assert_eq!(calls.load(SeqCst), 3);
        };
        tokio::select! {
            () = check => panic!("checks stopped"),
            result = timeout(Duration::from_secs(25), exercise) => result.unwrap(),
        }
        host.abort();
    }
}
