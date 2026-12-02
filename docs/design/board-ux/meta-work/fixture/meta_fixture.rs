use std::sync::Arc;

use serde_json::{Value, json};
use inspan::app::{App, ExecuteRequest};
use inspan::board::BOARD;
use inspan::clock::{FakeClock, iso, plus_minutes};
use inspan::config::Config;
use inspan::drift::Home;
use inspan::fake::{
    FakeDesktop, FakeGitHub, FakeGitLab, FakeRemotes, FakeT3, FakeTailscale, check_run, github_issue, github_pr,
    head_commit, pending_check, project, provider, pull_request, thread,
};
use inspan::server;
use inspan::store::Store;

const NOW: &str = "2026-11-25T18:00:00Z";
const REPOS: &[&str] = &["widgets", "ledger", "gizmo", "atlas"];
const FLOW: &str = "flow";

struct Fx {
    app: Arc<App>,
    fake: Arc<FakeT3>,
    gh: Arc<FakeGitHub>,
    clock: Arc<FakeClock>,
    now: jiff::Timestamp,
    tickets: std::sync::Mutex<std::collections::BTreeMap<String, String>>,
    settled: std::sync::Mutex<Vec<String>>,
    runs: std::sync::Mutex<Vec<Value>>,
    _dir: tempfile::TempDir,
}

struct Issue {
    repo: &'static str,
    n: u64,
    title: &'static str,
    labels: &'static [&'static str],
    parent: Option<u64>,
    blockers: &'static [(&'static str, u64)],
    closed: bool,
}

const fn is(repo: &'static str, n: u64, title: &'static str, labels: &'static [&'static str]) -> Issue {
    Issue { repo, n, title, labels, parent: None, blockers: &[], closed: false }
}

const fn sub(
    repo: &'static str,
    n: u64,
    title: &'static str,
    parent: u64,
    blockers: &'static [(&'static str, u64)],
) -> Issue {
    Issue { repo, n, title, labels: &[], parent: Some(parent), blockers, closed: false }
}

const ISSUES: &[Issue] = &[
    is("widgets", 100, "Sync engine v2", &["track: sync"]),
    sub("widgets", 103, "Migrate sync state to the v2 schema", 100, &[]),
    sub("widgets", 106, "Sync metrics dashboard", 100, &[]),
    sub("widgets", 109, "Document the sync protocol", 100, &[]),
    sub("widgets", 101, "Add a sync cursor to the change log", 100, &[("widgets", 109)]),
    sub("widgets", 102, "Batch outbound sync writes", 100, &[("widgets", 106)]),
    sub("widgets", 104, "Backfill cursors for existing tenants", 100, &[("widgets", 103)]),
    sub("widgets", 105, "Drop the v1 sync tables", 100, &[("widgets", 103), ("widgets", 104)]),
    sub("widgets", 107, "Resume sync after a crash", 100, &[("widgets", 103)]),
    sub("widgets", 108, "Sync settings page", 100, &[("widgets", 105)]),
    sub("widgets", 110, "Conflict resolution", 100, &[]),
    sub("widgets", 111, "Detect concurrent edits", 110, &[]),
    sub("widgets", 112, "Last-writer-wins merge policy", 110, &[("widgets", 111)]),
    sub("widgets", 114, "Show conflicts in the activity log", 110, &[("widgets", 112)]),
    Issue { closed: true, ..sub("widgets", 113, "Conflict audit trail", 110, &[]) },
    is("widgets", 140, "Crash when the export path has a trailing slash", &["bug"]),
    is("widgets", 141, "Typo in the CLI help for --since", &["bug", "priority: low"]),
    is("widgets", 142, "Flaky retry test on CI", &["track: ci"]),
    is("ledger", 40, "Move invoices to the new ledger table", &["track: ledger-v2"]),
    is("ledger", 45, "Rounding error on multi-currency totals", &["bug", "priority: high"]),
    is("ledger", 50, "Billing: invoice line items table", &["track: billing"]),
    Issue { blockers: &[("ledger", 50)], ..is("ledger", 51, "Billing: proration rules", &["track: billing"]) },
    Issue { blockers: &[("ledger", 50)], ..is("ledger", 52, "Billing: tax lookup service", &["track: billing"]) },
    Issue {
        blockers: &[("ledger", 51), ("ledger", 52)],
        ..is("ledger", 53, "Billing: invoice PDF renderer", &["track: billing"])
    },
    Issue { blockers: &[("ledger", 53)], ..is("ledger", 54, "Billing: dunning emails", &["track: billing"]) },
    Issue {
        blockers: &[("widgets", 103)],
        ..is("ledger", 58, "Billing: sync invoices to the widgets tenant", &["track: billing"])
    },
    is("gizmo", 20, "Offline mode", &["track: offline"]),
    sub("gizmo", 21, "Cache API responses on the device", 20, &[]),
    sub("gizmo", 22, "Queue writes while offline", 20, &[]),
    sub("gizmo", 23, "Conflict banner when back online", 20, &[("gizmo", 22)]),
    sub("gizmo", 24, "Offline end-to-end tests", 20, &[("gizmo", 21), ("gizmo", 22)]),
    is("atlas", 5, "Tile cache misses on zoom level 18", &["bug"]),
    is("atlas", 7, "Map tiles 404 behind the proxy", &["bug"]),
    is("atlas", 9, "Choose a default basemap for new projects", &[]),
    is("atlas", 11, "Upgrade the tile cache library", &[]),
];

struct Filed {
    by: &'static str,
    repo: &'static str,
    n: u64,
    title: &'static str,
    track: Option<&'static str>,
    priority: Option<&'static str>,
    blocked_by: Option<&'static str>,
    at: f64,
}

const fn filed(by: &'static str, repo: &'static str, n: u64, title: &'static str, at: f64) -> Filed {
    Filed { by, repo, n, title, track: None, priority: None, blocked_by: None, at }
}

const FILED: &[Filed] = &[
    Filed { track: Some("sync"), ..filed("widgets#103", "widgets", 150, "Null cursors break the v2 migration", -41.0) },
    Filed {
        track: Some("sync"),
        blocked_by: Some("widgets#103"),
        ..filed("widgets#103", "widgets", 151, "Add a dry-run flag to the sync migration", -39.0)
    },
    Filed { track: Some("sync"), ..filed("widgets#101", "widgets", 152, "Cursor column needs an index", -96.0) },
    Filed {
        track: Some("ci"),
        ..filed("widgets#102", "widgets", 153, "Batch writer test leaks a tokio runtime", -44.0)
    },
    Filed {
        priority: Some("low"),
        ..filed("widgets#111", "widgets", 154, "Clock skew test is order dependent", -22.0)
    },
    Filed { track: Some("sync"), ..filed("widgets#100", "widgets", 155, "Sync engine v2 rollout checklist", -12.0) },
    Filed { track: Some("billing"), ..filed("ledger#51", "ledger", 70, "Proration rounds half-cents down", -64.0) },
    Filed {
        track: Some("billing"),
        blocked_by: Some("ledger#53"),
        ..filed("ledger#52", "ledger", 71, "Tax lookup needs a cache", -58.0)
    },
    Filed {
        priority: Some("high"),
        ..filed("ledger#40", "ledger", 72, "Old invoice IDs collide after the move", -18.0)
    },
    Filed { track: Some("ledger-v2"), ..filed("ledger#40", "ledger", 73, "Archive the legacy invoice table", -16.0) },
    Filed { track: Some("billing"), ..filed("ledger#51", "ledger", 74, "Credit notes skip proration", -9.0) },
    Filed { track: Some("offline"), ..filed("gizmo#21", "gizmo", 30, "Cache eviction ignores the size cap", -395.0) },
    Filed { track: Some("offline"), ..filed("gizmo#22", "gizmo", 31, "Write queue loses order on restart", -380.0) },
    Filed { priority: Some("high"), ..filed("atlas#7", "atlas", 20, "Proxy strips the tile auth header", -33.0) },
    Filed { ..filed("atlas#7", "atlas", 21, "Retry tiles with jittered backoff", -27.0) },
    Filed { ..filed("atlas#9", "atlas", 22, "Basemap picker needs a preview", -6.0) },
];

const NOTES: &[(&str, f64, &str)] = &[
    ("gizmo#21", -412.0, "worker 1 started on the response cache"),
    ("gizmo#22", -405.0, "worker 1 started on the offline write queue"),
    ("gizmo#21", -371.0, "draft PR #31 opened, waiting on device test farm"),
    ("gizmo#22", -362.0, "paused: needs a decision on queue persistence"),
    ("ledger#40", -300.0, "PR 1/3 merged at 5a1c9e0"),
    ("ledger#40", -205.0, "worker 2 picked up PR 2/3"),
    ("widgets#103", -170.0, "migration dry run failed on 3 tenants"),
    ("atlas#7", -150.0, "reproduced the 404 behind the staging proxy"),
    ("widgets#111", -120.0, "sol-loop round 1 started on 2 commits"),
    ("widgets#101", -97.0, "opened PR, waiting on CI"),
    ("ledger#51", -80.0, "rebased on origin/main, no conflicts"),
    ("widgets#103", -74.0, "checks failing on head 7c2e1f4: migrate_v2 test"),
    ("widgets#102", -66.0, "draft PR open while the batch size is tuned"),
    ("ledger#52", -52.0, "opened PR, checks pending"),
    ("widgets#140", -47.0, "cargo test --release passed (318 tests)"),
    ("widgets#111", -38.0, "sol-loop agreed after 2 rounds"),
    ("widgets#103", -30.0, "retrying the migration test (2 of 2) failed again"),
    ("atlas#7", -21.0, "PR open, waiting on review"),
    ("widgets#101", -14.0, "review comment answered, pushed 1 fix"),
    ("ledger#51", -8.0, "checks passed on head 0e41b2d"),
    ("widgets#140", -5.0, "checks passed, ready to merge"),
    ("widgets#100", -3.0, "run-1: 2 done, 4 running, 6 waiting"),
];

fn issue_key(label: &str) -> (&str, u64) {
    let (repo, n) = label.split_once('#').unwrap();
    (repo, n.parse().unwrap())
}

impl Fx {
    fn new() -> Fx {
        let dir = tempfile::tempdir().unwrap();
        let config = Config::from_value(json!({
            "maxTicketsTotal": 14,
            "maxActiveWork": 13,
            "updateCheck": false,
            "flow": {
                "repos": REPOS.iter().map(|r| format!("acme/{r}")).collect::<Vec<_>>(),
                "optIn": {"label": FLOW},
                "maxTickets": 13,
                "launch": "ask",
            },
        }))
        .unwrap();
        let fake = Arc::new(FakeT3::with_tools(Vec::new()));
        fake.set_providers(vec![provider("claudeAgent", "claudeAgent", &["claude-opus-5-5", "claude-sonnet-5-5"])]);
        let now: jiff::Timestamp = NOW.parse().unwrap();
        let clock = Arc::new(FakeClock::at(&iso(plus_minutes(now, -480.0))));
        fake.set_clock(clock.clone());
        let remotes = Arc::new(FakeRemotes::default());
        for r in REPOS {
            remotes.set(&format!("/src/acme/{r}"), &format!("git@github.com:acme/{r}.git"));
        }
        fake.set_projects(REPOS.iter().map(|r| project(&format!("proj-{r}"), &format!("/src/acme/{r}"))).collect());
        let gh = Arc::new(FakeGitHub::default());
        let store = Arc::new(Store::open(dir.path()).unwrap());
        let app = App::with_forges(
            config,
            store,
            fake.clone(),
            clock.clone(),
            remotes,
            gh.clone(),
            Arc::new(FakeGitLab::default()),
            Arc::new(FakeDesktop::default()),
            Arc::new(FakeTailscale::default()),
        );
        app.wf.set_skills_home(Home::under(&dir.path().join("home")));
        app.wf.set_slot_folders(inspan::slots::Folders::under(&dir.path().join("home"), None));
        app.wf.set_config_path(dir.path().join("t3cm-config.json"));
        Fx {
            app,
            fake,
            gh,
            clock,
            now,
            tickets: Default::default(),
            settled: Default::default(),
            runs: Default::default(),
            _dir: dir,
        }
    }

    fn at(&self, minutes: f64) {
        self.clock.set(&iso(plus_minutes(self.now, minutes)));
    }

    fn stamp(&self, minutes: f64) -> String {
        iso(plus_minutes(self.now, minutes))
    }

    async fn wf(&self, me: &str, method: &str, args: Value) -> Value {
        self.app.wf.dispatch(method, Some(me), args).await.unwrap_or_else(|e| panic!("wf.{method} as {me}: {e:#}"))
    }

    async fn js(&self, code: &str) -> Value {
        let out = self
            .app
            .execute(ExecuteRequest {
                code: code.into(),
                session: None,
                timeout_ms: None,
                caller: None,
                caller_from_arg: false,
                reported: Default::default(),
            })
            .await;
        assert!(!out.is_error, "{code}: {}", out.text);
        serde_json::from_str::<Value>(&out.text).map(|v| v["result"].clone()).unwrap_or(Value::Null)
    }

    fn issues(&self) {
        for (k, i) in ISSUES.iter().enumerate() {
            let repo = format!("acme/{}", i.repo);
            let created = format!("2026-11-{:02}T{:02}:00:00Z", 2 + k % 20, 9 + k % 8);
            self.gh.set_issue(&repo, github_issue(i.n, i.title, i.labels, &created));
            if let Some(p) = i.parent {
                self.gh.set_parent(&repo, i.n, (&repo, p));
            }
            let blockers: Vec<(String, u64)> = i.blockers.iter().map(|(r, n)| (format!("acme/{r}"), *n)).collect();
            let refs: Vec<(&str, u64)> = blockers.iter().map(|(r, n)| (r.as_str(), *n)).collect();
            self.gh.set_blockers(&repo, i.n, &refs);
            if i.closed {
                self.gh.close_issue(&repo, i.n);
            }
        }
        self.gh.set_milestone("acme/atlas", 11, "v2.3", Some("2026-12-05T00:00:00Z"));
        self.gh.set_milestone("acme/atlas", 7, "v2.3", Some("2026-12-05T00:00:00Z"));
    }

    fn file(&self, f: &Filed) {
        let repo = format!("acme/{}", f.repo);
        let mut labels: Vec<String> = Vec::new();
        if let Some(t) = f.track {
            labels.push(format!("track: {t}"));
        }
        if let Some(p) = f.priority {
            labels.push(format!("priority: {p}"));
        }
        let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
        self.gh.set_issue(&repo, github_issue(f.n, f.title, &labels, &self.stamp(f.at)));
        if let Some(b) = f.blocked_by {
            let (r, n) = issue_key(b);
            self.gh.set_blockers(&repo, f.n, &[(&format!("acme/{r}"), n)]);
        }
    }

    fn opt_in(&self, repo: &str, n: u64) {
        let full = format!("acme/{repo}");
        let mut labels: Vec<Value> = self.gh.issue(&full, n).unwrap()["labels"]["nodes"].as_array().unwrap().clone();
        labels.push(json!({"name": FLOW}));
        self.gh.update_issue(&full, n, json!({"labels": {"nodes": labels}}));
    }

    fn title_of(&self, label: &str) -> String {
        let (repo, n) = issue_key(label);
        let issue = self.gh.issue(&format!("acme/{repo}"), n).unwrap();
        format!("{label}: {}", issue["title"].as_str().unwrap())
    }

    fn clock_now(&self) -> String {
        iso(inspan::clock::Clock::now(&*self.clock))
    }

    async fn worker(&self, ticket: &str, label: &str, k: usize, of: usize, status: &str) -> String {
        let me = format!("mcp:{}-w{k}", label.replace('#', "-"));
        let wl = if of > 1 { format!("{label} PR {k}/{of}") } else { format!("{label} PR") };
        let mut th = thread(&me, status, &self.clock_now());
        th["title"] = json!(wl);
        th["link"] = json!(format!("https://t3.example/threads/{}", me.replace(':', "-")));
        self.fake.put(th);
        let mut args = json!({"parent": ticket, "label": wl, "role": "worker"});
        if of > 1 {
            args["part"] = json!(format!("{k}/{of}"));
        }
        self.wf(&me, "join", args).await;
        me
    }

    fn live(&self, th: &str, status: &str, prs: &[(&str, u64, &str)]) {
        let list: Vec<Value> = prs.iter().map(|(r, n, s)| pull_request(&format!("acme/{r}"), *n, s)).collect();
        self.fake.update(th, json!({"status": status, "pullRequests": list, "updatedAt": self.clock_now()}));
    }

    fn pr(&self, repo: &str, n: u64, head: &str, kind: &str) {
        let repo = format!("acme/{repo}");
        let mut pr = github_pr(head, "CLEAN", false);
        match kind {
            "failing" => {
                pr["mergeStateStatus"] = json!("UNSTABLE");
                pr["reviewDecision"] = json!("APPROVED");
                pr["commits"] =
                    head_commit(head, json!([check_run("ci", "SUCCESS"), check_run("migrate_v2", "FAILURE")]));
            }
            "pending" => {
                pr["mergeStateStatus"] = json!("BLOCKED");
                pr["commits"] = head_commit(head, json!([pending_check("ci")]));
            }
            "draft" => {
                pr["isDraft"] = json!(true);
                pr["mergeStateStatus"] = json!("DRAFT");
                pr["commits"] = head_commit(head, json!([check_run("ci", "SUCCESS")]));
            }
            "review" => {
                pr["mergeStateStatus"] = json!("BLOCKED");
                pr["reviewDecision"] = json!("REVIEW_REQUIRED");
                pr["commits"] = head_commit(head, json!([check_run("ci", "SUCCESS")]));
            }
            _ => {
                pr["reviewDecision"] = json!("APPROVED");
                pr["commits"] = head_commit(head, json!([check_run("ci", "SUCCESS")]));
            }
        }
        self.gh.set_pr(&repo, n, pr);
    }

    fn merged(&self, repo: &str, n: u64, at: f64) {
        self.pr(repo, n, &format!("{n:07x}"), "ready");
        self.gh.finish(&format!("acme/{repo}"), n, "MERGED", Some(&self.stamp(at)), Some(&format!("{n:040x}")));
    }

    async fn finish(&self, label: &str, pr: (&str, u64)) {
        let (repo, n) = issue_key(label);
        let th = self.tickets.lock().unwrap()[label].clone();
        let w = self.worker(&th, label, 1, 1, "idle").await;
        self.merged(pr.0, pr.1, self.minute());
        self.live(&w, "idle", &[(pr.0, pr.1, "merged")]);
        self.app.wf.tick().await.unwrap();
        self.wf(&w, "send", json!({"kind": "handoff", "body": format!("merged #{}", pr.1)})).await;
        self.gh.close_issue(&format!("acme/{repo}"), n);
        self.wf(&th, "send", json!({"kind": "handoff", "body": format!("merged #{} and closed {label}", pr.1)})).await;
    }

    fn minute(&self) -> f64 {
        let now = inspan::clock::Clock::now(&*self.clock);
        (now.as_second() - self.now.as_second()) as f64 / 60.0
    }

    async fn join_new(&self) {
        let launched = self.fake.launched();
        for (i, l) in launched.iter().enumerate() {
            let title = l["title"].as_str().unwrap_or_default();
            let Some((label, _)) = title.split_once(':') else { continue };
            let th = format!("launch:{}", i + 1);
            let known = self.tickets.lock().unwrap().values().any(|v| *v == th);
            if known || self.settled.lock().unwrap().contains(&th) {
                continue;
            }
            self.fake.update(
                &th,
                json!({"title": self.title_of(label), "status": "idle", "updatedAt": self.clock_now(),
                "blockedOnThreadWait": true}),
            );
            self.wf(&th, "join", json!({"parent": BOARD, "label": label, "role": "ticket"})).await;
            self.tickets.lock().unwrap().insert(label.to_string(), th);
        }
    }

    fn ticket(&self, label: &str) -> String {
        let t = self.tickets.lock().unwrap();
        t.get(label).cloned().unwrap_or_else(|| {
            let titles: Vec<Value> = self.fake.launched().iter().map(|l| l["title"].clone()).collect();
            panic!("no ticket {label}; launched {titles:?}")
        })
    }

    async fn run(&self, ev: &Ev) {
        match ev {
            Ev::Earlier(k) => {
                let label = EARLIER[*k];
                let (repo, n) = issue_key(label);
                self.gh.set_issue(
                    &format!("acme/{repo}"),
                    github_issue(n, &format!("Earlier fix {}", k + 1), &[], "2026-11-20T10:00:00Z"),
                );
                self.js(&format!("async () => wf.launchTicket({{ issue: 'acme/{repo}#{n}' }})")).await;
                self.join_new().await;
                self.finish(label, (repo, 80 + *k as u64)).await;
                let th = self.ticket(label);
                self.app.wf.settle_ticket(&th).await.unwrap();
                self.tickets.lock().unwrap().remove(label);
                self.settled.lock().unwrap().push(th);
            }
            Ev::Launch(label, parent) => {
                let (repo, n) = issue_key(label);
                let parent = parent.map(|p| format!("'acme/{p}'")).unwrap_or_else(|| "undefined".into());
                self.js(&format!("async () => wf.launchTicket({{ issue: 'acme/{repo}#{n}', parentIssue: {parent} }})"))
                    .await;
                self.join_new().await;
            }
            Ev::Start(code) => {
                let r = self.js(code).await;
                self.runs.lock().unwrap().push(r);
                self.join_new().await;
            }
            Ev::Worker(label, k, of, status, prs) => {
                self.join_new().await;
                let th = self.ticket(label);
                let me = self.worker(&th, label, *k, *of, status).await;
                for (repo, n, _) in prs.iter() {
                    if let Some((_, _, head, kind)) = PRS.iter().find(|(r, m, ..)| r == repo && m == n) {
                        if *kind == "merged" {
                            self.merged(repo, *n, self.minute());
                        } else {
                            self.pr(repo, *n, head, kind);
                        }
                    }
                }
                self.live(&me, status, prs);
                let idle_watching = *status == "idle" && !prs.is_empty() && !label.starts_with("gizmo");
                if idle_watching {
                    self.fake.update(&me, json!({"pendingBackgroundTasks": [{"id": "pr-watch"}]}));
                }
            }
            Ev::WorkerDone(label, k) => {
                let me = format!("mcp:{}-w{k}", label.replace('#', "-"));
                self.wf(&me, "send", json!({"kind": "handoff", "body": "merged, handing back"})).await;
            }
            Ev::Finish(label, repo, n) => self.finish(label, (repo, *n)).await,
            Ev::Note(label, body) => {
                let th = self.ticket(label);
                self.wf(&th, "send", json!({"kind": "note", "body": body})).await;
            }
            Ev::Pause(label) => {
                let th = self.ticket(label);
                self.wf(&th, "pause", json!({})).await;
            }
            Ev::File(k) => {
                let f = &FILED[*k];
                self.file(f);
                let by = self.ticket(f.by);
                let mut args = json!({"url": format!("https://github.com/acme/{}/issues/{}", f.repo, f.n), "title": f.title, "sync": false});
                if let Some(tr) = f.track {
                    args["track"] = json!(tr);
                }
                if let Some(p) = f.priority {
                    args["priority"] = json!(p);
                }
                if let Some(b) = f.blocked_by {
                    args["blockedBy"] = json!([format!("acme/{b}")]);
                }
                self.wf(&by, "issue", args).await;
            }
            Ev::Send(label, msg) => {
                let th = self.ticket(label);
                let msg: Value = serde_json::from_str(msg).unwrap();
                self.wf(&th, "send", msg).await;
            }
            Ev::Said(label, text) => {
                let th = self.ticket(label);
                self.fake.set_items(&th, vec![json!({"type": "assistant_message", "position": 1, "text": text})]);
            }
            Ev::OptIn => {
                for (repo, n) in [("widgets", 141), ("widgets", 142), ("ledger", 45), ("atlas", 11)] {
                    self.opt_in(repo, n);
                }
                for f in FILED.iter().filter(|f| f.track.is_some()) {
                    self.opt_in(f.repo, f.n);
                }
            }
            Ev::Tick => {
                self.app.wf.tick().await.unwrap();
            }
            Ev::Reconcile => {
                self.app.wf.reconcile().await.unwrap();
                self.js("async () => wf.flow.next()").await;
                self.join_new().await;
            }
        }
    }

    async fn seed(&self) -> Value {
        self.issues();
        let mut timeline = timeline();
        timeline.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (at, ev) in &timeline {
            self.at(*at);
            self.run(ev).await;
        }
        self.at(0.0);
        self.app.wf.tick().await.unwrap();
        self.app.wf.reconcile().await.unwrap();
        self.app.wf.tick().await.unwrap();
        json!(self.runs.lock().unwrap().clone())
    }
}

enum Ev {
    Earlier(usize),
    Launch(&'static str, Option<&'static str>),
    Start(&'static str),
    Worker(&'static str, usize, usize, &'static str, &'static [(&'static str, u64, &'static str)]),
    WorkerDone(&'static str, usize),
    Finish(&'static str, &'static str, u64),
    Note(&'static str, &'static str),
    Pause(&'static str),
    File(usize),
    Send(&'static str, &'static str),
    Said(&'static str, &'static str),
    OptIn,
    Tick,
    Reconcile,
}

const EARLIER: &[&str] = &["widgets#90", "ledger#33", "atlas#3", "gizmo#12", "widgets#88", "ledger#30"];

const PRS: &[(&str, u64, &str, &str)] = &[
    ("widgets", 201, "a01c3e9", "review"),
    ("widgets", 202, "b7d9e02", "draft"),
    ("widgets", 203, "7c2e1f4", "failing"),
    ("widgets", 211, "d31f8a0", "ready"),
    ("widgets", 240, "e5a2b61", "pending"),
    ("ledger", 41, "5a1c9e0", "merged"),
    ("ledger", 44, "9f03c5a", "ready"),
    ("ledger", 61, "0e41b2d", "ready"),
    ("ledger", 62, "4b8c0d7", "pending"),
    ("gizmo", 31, "c0ffee1", "draft"),
    ("atlas", 12, "1a2b3c4", "review"),
];

const BLOCKER: &str = r#"{"kind": "blocker", "body": "**ACTION NEEDED:** decide how the v2 migration treats tenants with null cursors, here: https://github.com/acme/widgets/pull/203\nThe migrate_v2 check fails on 3 tenants whose cursor is null. Backfilling them is a data change the repo reserves for a person."}"#;
const SCOPE: &str = r#"{"kind": "gate", "gate": "scope", "body": "**ACTION NEEDED:** reply \"streets\" or \"satellite\" to pick the default basemap for new projects per the checklist, here: https://github.com/acme/atlas/issues/9\nBasemap checklist:\n- streets: vector tiles, labels stay sharp, fits the 2 MB first-load budget\n- satellite: raster imagery, needs the imagery license, about 9 MB on first load\n- either way, the style switcher stays", "options": ["streets", "satellite"]}"#;
const SCOPE_SAID: &str = "The basemap is the last open question on atlas#9. Before you pick, the checklist from the issue:\n\
- streets: vector tiles, labels stay sharp, fits the 2 MB first-load budget\n\
- satellite: raster imagery, needs the imagery license, about 9 MB on first load\n\
- either way, the style switcher stays\n\
I sent the choice to the board and will wait for it.";
const MERGE: &str = r#"{"kind": "gate", "gate": "merge", "body": "**ACTION NEEDED:** reply \"merge\" to merge #44 (PR 2 of 3) at head 9f03c5a, here: https://github.com/acme/ledger/pull/44", "options": ["merge", "hold"]}"#;

fn timeline() -> Vec<(f64, Ev)> {
    let mut t: Vec<(f64, Ev)> = Vec::new();
    for k in 0..EARLIER.len() {
        t.push((-475.0 + k as f64 * 6.0, Ev::Earlier(k)));
    }
    t.extend([
        (-430.0, Ev::Launch("gizmo#21", Some("gizmo#20"))),
        (-425.0, Ev::Launch("gizmo#22", Some("gizmo#20"))),
        (-415.0, Ev::Worker("gizmo#21", 1, 1, "idle", &[("gizmo", 31, "open")])),
        (-410.0, Ev::Worker("gizmo#22", 1, 1, "idle", &[])),
        (-361.0, Ev::Pause("gizmo#22")),
        (-330.0, Ev::Launch("ledger#40", None)),
        (-325.0, Ev::Worker("ledger#40", 1, 3, "idle", &[("ledger", 41, "merged")])),
        (-302.0, Ev::WorkerDone("ledger#40", 1)),
        (-300.0, Ev::Launch("widgets#100", None)),
        (-298.0, Ev::Start("async () => wf.flow.start({ epic: 'acme/widgets#100', slots: 4 })")),
        (-290.0, Ev::Worker("widgets#103", 1, 1, "idle", &[("widgets", 203, "open")])),
        (-288.0, Ev::Worker("widgets#111", 1, 1, "running", &[("widgets", 211, "open")])),
        (-260.0, Ev::Start("async () => wf.flow.start({ lane: 'billing', slots: 2 })")),
        (-240.0, Ev::Launch("atlas#5", None)),
        (-205.0, Ev::Worker("ledger#40", 2, 3, "idle", &[("ledger", 44, "open")])),
        (-200.0, Ev::Launch("atlas#7", None)),
        (-195.0, Ev::Worker("atlas#7", 1, 1, "running", &[("atlas", 12, "open")])),
        (-190.0, Ev::Launch("atlas#9", None)),
        (-180.0, Ev::Launch("widgets#140", None)),
        (-175.0, Ev::Worker("widgets#140", 1, 1, "idle", &[("widgets", 240, "open")])),
        (-160.0, Ev::Finish("widgets#106", "widgets", 206)),
        (-140.0, Ev::Finish("widgets#109", "widgets", 209)),
        (-125.0, Ev::Finish("ledger#50", "ledger", 60)),
        (-110.0, Ev::Finish("atlas#5", "atlas", 10)),
        (-105.0, Ev::Reconcile),
        (-100.0, Ev::Worker("widgets#101", 1, 1, "running", &[("widgets", 201, "open")])),
        (-99.0, Ev::Worker("widgets#102", 1, 1, "running", &[("widgets", 202, "open")])),
        (-98.0, Ev::Worker("ledger#51", 1, 1, "running", &[("ledger", 61, "open")])),
        (-97.0, Ev::Worker("ledger#52", 1, 1, "running", &[("ledger", 62, "open")])),
        (-36.0, Ev::Send("widgets#103", BLOCKER)),
        (-25.0, Ev::Send("atlas#9", SCOPE)),
        (-24.5, Ev::Said("atlas#9", SCOPE_SAID)),
        (-11.0, Ev::Send("ledger#40", MERGE)),
        (-1.0, Ev::OptIn),
    ]);
    for (label, at, body) in NOTES {
        t.push((*at, Ev::Note(label, body)));
    }
    for (k, f) in FILED.iter().enumerate() {
        t.push((f.at, Ev::File(k)));
    }
    for at in [-400.0, -300.0, -200.0, -120.0, -60.0, -20.0] {
        t.push((at + 0.5, Ev::Tick));
    }
    t
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "manual: serves the meta-work audit fixture"]
async fn serve_meta_fixture() {
    let port: u16 = std::env::var("META_FIXTURE_PORT").ok().and_then(|s| s.parse().ok()).unwrap_or(47795);
    let fx = Fx::new();
    let run = fx.seed().await;
    if std::env::var("META_FIXTURE_DEBUG").is_ok() {
        eprintln!("RUN {run}");
    }
    let (listener, addr) = server::bind(port).await.unwrap();
    eprintln!("META_FIXTURE_READY http://{addr}/");
    server::serve(fx.app.clone(), listener, std::future::pending::<()>()).await.unwrap();
}
