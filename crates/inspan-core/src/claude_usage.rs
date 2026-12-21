use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use jiff::Timestamp;
use serde_json::Value;
use tokio::sync::Mutex;

use crate::clock::{Clock, SystemClock, iso, parse_ts, plus_minutes};
use crate::platform::home;
use crate::t3::BoxFut;
use crate::usage::{DriverUsage, Instance, Usage};

pub const DRIVER: &str = "claudeAgent";
pub const API_URL: &str = "https://api.anthropic.com/api/oauth/usage";
pub const CACHE_MINUTES: f64 = 5.0;
const MAX_BACKOFF_MINUTES: f64 = 60.0;
const WINDOWS: &[&str] = &["five_hour", "seven_day"];
const TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, PartialEq)]
pub struct Reply {
    pub status: u16,
    pub retry_after_secs: Option<u64>,
    pub body: Value,
}

pub trait UsageApi: Send + Sync {
    fn get<'a>(&'a self, token: &'a str) -> BoxFut<'a, Result<Reply>>;
}

pub struct HttpUsageApi {
    url: String,
    http: reqwest::Client,
}

impl HttpUsageApi {
    pub fn new(url: &str) -> HttpUsageApi {
        let http = reqwest::Client::builder()
            .user_agent(concat!("inspan/", env!("INSPAN_VERSION")))
            .timeout(TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("http client");
        HttpUsageApi { url: url.into(), http }
    }
}

impl UsageApi for HttpUsageApi {
    fn get<'a>(&'a self, token: &'a str) -> BoxFut<'a, Result<Reply>> {
        Box::pin(async move {
            let resp = self
                .http
                .get(&self.url)
                .bearer_auth(token)
                .header("Accept", "application/json")
                .header("anthropic-beta", "oauth-2025-04-20")
                .send()
                .await
                .map_err(|e| anyhow!("could not reach {}: {}", self.url, e.without_url()))?;
            let status = resp.status().as_u16();
            let retry_after_secs = resp
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.trim().parse().ok());
            let body = resp.json::<Value>().await.unwrap_or(Value::Null);
            Ok(Reply { status, retry_after_secs, body })
        })
    }
}

struct Cached {
    until: Timestamp,
    usage: Result<Usage, String>,
}

type ConfigDir = Box<dyn Fn() -> Result<Option<PathBuf>> + Send + Sync>;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    Home(PathBuf),
    Unknown(String),
}

pub struct ClaudeUsage {
    api: Arc<dyn UsageApi>,
    clock: Arc<dyn Clock>,
    user_home: PathBuf,
    config_dir: ConfigDir,
    cache: std::sync::Mutex<BTreeMap<Key, Arc<Mutex<Option<Cached>>>>>,
}

impl ClaudeUsage {
    pub fn new(api: Arc<dyn UsageApi>, clock: Arc<dyn Clock>, user_home: PathBuf) -> ClaudeUsage {
        ClaudeUsage { api, clock, user_home, config_dir: Box::new(|| Ok(None)), cache: Default::default() }
    }

    pub fn with_config_dir(mut self, f: impl Fn() -> Result<Option<PathBuf>> + Send + Sync + 'static) -> ClaudeUsage {
        self.config_dir = Box::new(f);
        self
    }

    pub fn production() -> ClaudeUsage {
        let t3_home = crate::t3_server::t3_home();
        ClaudeUsage::new(Arc::new(HttpUsageApi::new(API_URL)), Arc::new(SystemClock), home())
            .with_config_dir(move || t3_config_dir(&t3_home))
    }

    pub fn home_of(&self, instance: &Instance) -> Result<PathBuf> {
        let set = instance.config["homePath"].as_str().map(str::trim).filter(|s| !s.is_empty());
        Ok(match set {
            Some("~") => self.user_home.clone(),
            Some(p) if p.starts_with("~/") || p.starts_with("~\\") => self.user_home.join(&p[2..]),
            Some(p) => PathBuf::from(p),
            None => (self.config_dir)()
                .context("its Claude home depends on T3's CLAUDE_CONFIG_DIR, which inspan cannot read")?
                .unwrap_or_else(|| self.user_home.join(".claude")),
        })
    }

    async fn fetch(&self, home: &Path, now: Timestamp) -> Result<(Usage, Timestamp)> {
        let token = token(home, now)?;
        let reply = self.api.get(&token).await?;
        let now = self.clock.now();
        match reply.status {
            200..=299 => {
                let usage = tightest(&reply.body, now)?;
                let fresh = plus_minutes(now, CACHE_MINUTES);
                let until = usage.resets_at.as_deref().and_then(parse_ts).filter(|r| *r < fresh).unwrap_or(fresh);
                Ok((usage, until))
            }
            429 => {
                let wait = reply.retry_after_secs.map_or(CACHE_MINUTES, |s| s as f64 / 60.0);
                let until = plus_minutes(now, wait.clamp(CACHE_MINUTES, MAX_BACKOFF_MINUTES));
                Err(Backoff(until).into())
            }
            401 | 403 => bail!(
                "the usage endpoint refused the token (HTTP {}); inspan never refreshes it, so the next Claude run on this instance renews it",
                reply.status
            ),
            s => bail!("the usage endpoint answered HTTP {s}"),
        }
    }
}

pub fn t3_config_dir(t3_home: &Path) -> Result<Option<PathBuf>> {
    let server = crate::t3_server::server_identity_in(t3_home)
        .map_err(|e| anyhow!("inspan found no running T3 Code server: {e}"))?;
    let dir = crate::platform::process_env_for(&server, "CLAUDE_CONFIG_DIR")?;
    let current = crate::t3_server::server_identity_in(t3_home)
        .map_err(|e| anyhow!("inspan found no running T3 Code server: {e}"))?;
    if current != server {
        if current.pid() != server.pid() {
            bail!(
                "T3 Code server PID changed from {} to {} while reading its environment",
                server.pid(),
                current.pid()
            );
        }
        bail!("T3 Code server process {} restarted while reading its environment", server.pid());
    }
    Ok(dir.map(|v| v.trim().to_string()).filter(|v| !v.is_empty()).map(PathBuf::from))
}

#[derive(Debug)]
struct Backoff(Timestamp);

impl std::fmt::Display for Backoff {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "the usage endpoint is rate limiting inspan (HTTP 429), so inspan waits for its Retry-After before asking again"
        )
    }
}

impl std::error::Error for Backoff {}

fn token(home: &Path, now: Timestamp) -> Result<String> {
    let path = home.join(".credentials.json");
    let raw = std::fs::read_to_string(&path).with_context(|| format!("could not read {}", path.display()))?;
    let creds: Value = serde_json::from_str(&raw).map_err(|_| anyhow!("{} is not JSON", path.display()))?;
    let oauth = &creds["claudeAiOauth"];
    let token = oauth["accessToken"]
        .as_str()
        .filter(|t| !t.is_empty())
        .ok_or_else(|| anyhow!("{} holds no Claude OAuth access token", path.display()))?;
    if let Some(ms) = oauth["expiresAt"].as_i64()
        && Timestamp::from_millisecond(ms).is_ok_and(|t| t <= now)
    {
        bail!(
            "the OAuth token in {} has expired; inspan never refreshes it, so the next Claude run on this instance renews it",
            path.display()
        );
    }
    Ok(token.to_string())
}

pub fn tightest(body: &Value, now: Timestamp) -> Result<Usage> {
    let windows = WINDOWS.iter().filter_map(|w| {
        let used = body[*w]["utilization"].as_f64()?;
        let reset = body[*w]["resets_at"].as_str().and_then(parse_ts);
        if reset.is_some_and(|r| r <= now) {
            return None;
        }
        Some(Usage { left: (100.0 - used).clamp(0.0, 100.0), resets_at: reset.map(iso) })
    });
    windows
        .reduce(|a, b| if b.left < a.left { b } else { a })
        .ok_or_else(|| anyhow!("the usage endpoint reported no current five_hour or seven_day window"))
}

impl DriverUsage for ClaudeUsage {
    fn usage<'a>(&'a self, instance: &'a Instance) -> BoxFut<'a, Result<Usage, String>> {
        Box::pin(async move {
            let home = self.home_of(instance);
            let key = home.as_ref().map_or_else(|_| Key::Unknown(instance.id.clone()), |h| Key::Home(h.clone()));
            let slot = self.cache.lock().unwrap_or_else(|e| e.into_inner()).entry(key).or_default().clone();
            let mut cached = slot.lock().await;
            let now = self.clock.now();
            if let Some(c) = cached.as_ref().filter(|c| c.until > now) {
                return c.usage.clone();
            }
            let read = match home {
                Ok(home) => self.fetch(&home, now).await,
                Err(e) => Err(e),
            };
            let (usage, until) = match read {
                Ok((u, until)) => (Ok(u), until),
                Err(e) => {
                    let until = e.downcast_ref::<Backoff>().map_or(plus_minutes(now, CACHE_MINUTES), |b| b.0);
                    (Err(format!("{e:#}")), until)
                }
            };
            *cached = Some(Cached { until, usage: usage.clone() });
            usage
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::FakeClock;
    use crate::fake::FakeUsageApi;
    use serde_json::json;

    const NOW: &str = "2026-11-28T12:00:00Z";
    const SOON: &str = "2026-11-28T14:00:00Z";
    const WEEK: &str = "2026-12-02T21:00:00Z";

    struct Rig {
        dir: tempfile::TempDir,
        api: Arc<FakeUsageApi>,
        clock: Arc<FakeClock>,
        source: ClaudeUsage,
    }

    fn rig() -> Rig {
        let dir = tempfile::tempdir().unwrap();
        let api = Arc::new(FakeUsageApi::default());
        let clock = Arc::new(FakeClock::at(NOW));
        let source = ClaudeUsage::new(api.clone(), clock.clone(), dir.path().to_path_buf());
        Rig { dir, api, clock, source }
    }

    fn creds(home: &Path, token: &str, expires: Option<&str>) {
        std::fs::create_dir_all(home).unwrap();
        let ms = expires.map(|e| parse_ts(e).unwrap().as_millisecond());
        let body = json!({"claudeAiOauth": {"accessToken": token, "refreshToken": "never-used", "expiresAt": ms}});
        std::fs::write(home.join(".credentials.json"), body.to_string()).unwrap();
    }

    fn instance(id: &str, home: Option<&str>) -> Instance {
        let config = home.map_or(Value::Null, |h| json!({ "homePath": h }));
        Instance { id: id.into(), driver: DRIVER.into(), config }
    }

    #[test]
    fn the_tightest_window_sets_usage_left_and_its_reset() {
        let body = json!({"five_hour": {"utilization": 8.0, "resets_at": "2026-11-28T18:39:59.850900+00:00"},
                          "seven_day": {"utilization": 10.0, "resets_at": "2026-12-02T20:59:59.850920+00:00"}});
        let now = parse_ts(NOW).unwrap();
        assert_eq!(tightest(&body, now).unwrap(), Usage { left: 90.0, resets_at: Some("2026-12-02T20:59:59Z".into()) });
        let body = json!({"five_hour": null, "seven_day": {"utilization": 3.0, "resets_at": null}});
        assert_eq!(tightest(&body, now).unwrap(), Usage { left: 97.0, resets_at: None });
        let body = json!({"five_hour": {"utilization": 130.0, "resets_at": SOON}, "seven_day": null});
        assert_eq!(tightest(&body, now).unwrap().left, 0.0);
        assert!(tightest(&json!({"five_hour": null}), now).is_err());
        let body = json!({"five_hour": {"utilization": 99.0, "resets_at": "2026-11-28T11:00:00Z"},
                          "seven_day": {"utilization": 10.0, "resets_at": WEEK}});
        assert_eq!(tightest(&body, now).unwrap(), Usage { left: 90.0, resets_at: Some(WEEK.into()) });
    }

    #[test]
    fn a_home_comes_from_home_path_then_claude_config_dir_then_the_default() {
        let r = rig();
        let user = r.dir.path();
        let home = |s: &ClaudeUsage, h| s.home_of(&instance("a", h)).unwrap();
        assert_eq!(home(&r.source, Some("/srv/claude-a")), PathBuf::from("/srv/claude-a"));
        assert_eq!(home(&r.source, Some("~/.claude-2")), user.join(".claude-2"));
        assert_eq!(home(&r.source, Some("  ")), user.join(".claude"));
        assert_eq!(home(&r.source, None), user.join(".claude"));
        let env = ClaudeUsage::new(r.api.clone(), r.clock.clone(), user.into())
            .with_config_dir(|| Ok(Some("/etc/claude".into())));
        assert_eq!(home(&env, None), PathBuf::from("/etc/claude"));
        assert_eq!(home(&env, Some("/srv/b")), PathBuf::from("/srv/b"));
        let blind = ClaudeUsage::new(r.api.clone(), r.clock.clone(), user.into())
            .with_config_dir(|| Err(anyhow!("unreadable")));
        assert!(blind.home_of(&instance("a", None)).is_err());
        assert_eq!(home(&blind, Some("/srv/b")), PathBuf::from("/srv/b"));
    }

    #[tokio::test]
    async fn an_unknown_home_reports_nothing_and_reads_no_token() {
        let r = rig();
        creds(&r.dir.path().join(".claude"), "tok-a", Some(WEEK));
        r.api.windows("tok-a", None, Some((10.0, WEEK)));
        let blind = ClaudeUsage::new(r.api.clone(), r.clock.clone(), r.dir.path().into())
            .with_config_dir(|| Err(anyhow!("unreadable")));
        assert!(blind.usage(&instance("claudeAgent", None)).await.unwrap_err().contains("CLAUDE_CONFIG_DIR"));
        assert!(r.api.calls().is_empty());
    }

    struct Stalled {
        inner: Arc<FakeUsageApi>,
        token: &'static str,
        waiting: std::sync::atomic::AtomicBool,
        release: tokio::sync::Notify,
    }

    impl UsageApi for Stalled {
        fn get<'a>(&'a self, token: &'a str) -> BoxFut<'a, Result<Reply>> {
            Box::pin(async move {
                if token == self.token {
                    self.waiting.store(true, std::sync::atomic::Ordering::SeqCst);
                    self.release.notified().await;
                }
                self.inner.get(token).await
            })
        }
    }

    #[tokio::test]
    async fn a_slow_read_of_one_home_does_not_hold_up_another() {
        let r = rig();
        let (home_a, home_b) = (r.dir.path().join("a"), r.dir.path().join("b"));
        creds(&home_a, "tok-a", Some(WEEK));
        creds(&home_b, "tok-b", Some(WEEK));
        r.api.windows("tok-a", None, Some((10.0, WEEK)));
        r.api.windows("tok-b", None, Some((40.0, WEEK)));
        let api = Arc::new(Stalled {
            inner: r.api.clone(),
            token: "tok-a",
            waiting: Default::default(),
            release: Default::default(),
        });
        let source = Arc::new(ClaudeUsage::new(api.clone(), r.clock.clone(), r.dir.path().into()));
        let a = instance("a", home_a.to_str());
        let b = instance("b", home_b.to_str());
        assert_eq!(source.usage(&b).await.unwrap().left, 60.0);
        let slow = tokio::spawn({
            let source = source.clone();
            async move { source.usage(&a).await }
        });
        let reached = async {
            while !api.waiting.load(std::sync::atomic::Ordering::SeqCst) {
                tokio::task::yield_now().await;
            }
        };
        tokio::time::timeout(Duration::from_secs(1), reached).await.expect("a's read never reached the usage API");
        let fast = tokio::time::timeout(Duration::from_secs(1), source.usage(&b)).await;
        assert_eq!(fast.expect("b's cached reading waited on a's read").unwrap().left, 60.0);
        api.release.notify_one();
        assert_eq!(slow.await.unwrap().unwrap().left, 90.0);
    }

    #[tokio::test]
    async fn a_reading_is_cached_for_five_minutes() {
        let r = rig();
        creds(&r.dir.path().join(".claude"), "tok-a", Some(WEEK));
        r.api.windows("tok-a", Some((25.0, SOON)), Some((10.0, WEEK)));
        let a = instance("claudeAgent", None);
        assert_eq!(r.source.usage(&a).await, Ok(Usage { left: 75.0, resets_at: Some(SOON.into()) }));
        r.api.windows("tok-a", Some((50.0, SOON)), None);
        r.clock.advance_minutes(4);
        assert_eq!(r.source.usage(&a).await.unwrap().left, 75.0);
        r.clock.advance_minutes(1);
        assert_eq!(r.source.usage(&a).await.unwrap().left, 50.0);
        assert_eq!(r.api.calls(), ["tok-a", "tok-a"]);
    }

    #[tokio::test]
    async fn a_reading_expires_at_its_reset_when_that_comes_first() {
        let r = rig();
        creds(&r.dir.path().join(".claude"), "tok-a", Some(WEEK));
        r.api.windows("tok-a", Some((100.0, "2026-11-28T12:02:00Z")), None);
        let a = instance("claudeAgent", None);
        assert_eq!(r.source.usage(&a).await.unwrap().left, 0.0);
        r.api.windows("tok-a", Some((1.0, SOON)), None);
        r.clock.advance_minutes(2);
        assert_eq!(r.source.usage(&a).await.unwrap().left, 99.0);
    }

    #[tokio::test]
    async fn failures_report_nothing_and_wait_before_asking_again() {
        let r = rig();
        let home = r.dir.path().join(".claude");
        let a = instance("claudeAgent", None);
        assert!(r.source.usage(&a).await.is_err());
        creds(&home, "tok-a", Some(NOW));
        r.clock.advance_minutes(5);
        assert!(r.source.usage(&a).await.unwrap_err().contains("has expired"), "an expired token is not used");
        assert!(r.api.calls().is_empty());
        creds(&home, "tok-a", Some(WEEK));
        r.api.reply("tok-a", 401, None, json!({}));
        r.clock.advance_minutes(5);
        assert!(r.source.usage(&a).await.is_err());
        r.clock.advance_minutes(4);
        assert!(r.source.usage(&a).await.is_err());
        assert_eq!(r.api.calls().len(), 1);
    }

    #[tokio::test]
    async fn a_429_backs_off_for_its_retry_after() {
        let r = rig();
        creds(&r.dir.path().join(".claude"), "tok-a", Some(WEEK));
        r.api.reply("tok-a", 429, Some(20 * 60), json!({}));
        let a = instance("claudeAgent", None);
        assert!(r.source.usage(&a).await.is_err());
        r.api.windows("tok-a", None, Some((10.0, WEEK)));
        r.clock.advance_minutes(19);
        assert!(r.source.usage(&a).await.is_err());
        r.clock.advance_minutes(1);
        assert_eq!(r.source.usage(&a).await.unwrap().left, 90.0);
        r.api.reply("tok-a", 429, None, json!({}));
        r.clock.advance_minutes(5);
        assert!(r.source.usage(&a).await.is_err());
        r.api.windows("tok-a", None, Some((20.0, WEEK)));
        r.clock.advance_minutes(5);
        assert_eq!(r.source.usage(&a).await.unwrap().left, 80.0);
        assert_eq!(r.api.calls().len(), 4);
    }

    #[tokio::test]
    async fn instances_sharing_a_home_share_one_reading() {
        let r = rig();
        let home = r.dir.path().join("shared");
        creds(&home, "tok-s", Some(WEEK));
        r.api.windows("tok-s", None, Some((30.0, WEEK)));
        let path = home.to_str().unwrap();
        assert_eq!(r.source.usage(&instance("a", Some(path))).await.unwrap().left, 70.0);
        assert_eq!(r.source.usage(&instance("b", Some(path))).await.unwrap().left, 70.0);
        assert_eq!(r.api.calls().len(), 1);
    }
}
