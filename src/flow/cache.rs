use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use jiff::{SignedDuration, Timestamp};
use tokio::sync::watch;

use super::{Read, ReadScope, Reads, SourceControlEdges, SourceControlOpts, Ticket};
use crate::config::{Config, FlowConfig};
use crate::store::DismissedEdgeRow;
use crate::wf::Wf;

const FLOW_VIEW_FRESH: SignedDuration = SignedDuration::from_secs(20);

const SLOW_SCAN: Duration = Duration::from_secs(5);

const TICKET_CHURN_RETRIES: usize = 2;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Fresh {
    Cached,
    Join,
    New,
    Reuse,
}

pub(super) struct Scan {
    pub(super) id: u64,
    pub(super) reads: Reads,
    pub(super) raw: Vec<Read>,
    pub(super) all: Vec<Read>,
    pub(super) closed: HashSet<String>,
    pub(super) sc: SourceControlEdges,
    pub(super) dismissed: Vec<DismissedEdgeRow>,
    pub(super) at: String,
    pub(super) writes: Option<u64>,
    config: Option<Arc<Config>>,
}

type TicketKey = (String, Option<String>, Option<String>, Option<String>);

#[derive(Clone, PartialEq, Eq)]
struct Key {
    writes: u64,
    tickets: Vec<TicketKey>,
}

type Shared = std::result::Result<Arc<Scan>, Arc<anyhow::Error>>;

struct Done {
    id: u64,
    key: Key,
    at: Timestamp,
    scan: Arc<Scan>,
}

struct Running {
    id: u64,
    key: Key,
    rx: watch::Receiver<Option<Shared>>,
}

#[derive(Default)]
struct Slot {
    next: u64,
    done: Option<Done>,
    running: Vec<Running>,
}

#[derive(Default)]
pub(crate) struct ScanCache {
    slot: Mutex<Slot>,
}

enum Step {
    Miss,
    Recent(Arc<Scan>),
    Wait(watch::Receiver<Option<Shared>>),
    Lead(Leading),
}

impl ScanCache {
    pub(crate) fn clear(&self) {
        self.slot().done = None;
    }

    fn slot(&self) -> std::sync::MutexGuard<'_, Slot> {
        self.slot.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn step(self: &Arc<Self>, key: &Key, fresh: Fresh, now: Timestamp, reject: Option<u64>) -> Step {
        let mut slot = self.slot();
        if matches!(fresh, Fresh::Cached | Fresh::Reuse)
            && let Some(d) = slot.done.as_ref()
            && d.key == *key
            && Some(d.id) != reject
            && now.duration_since(d.at).abs() < FLOW_VIEW_FRESH
        {
            return Step::Recent(Arc::clone(&d.scan));
        }
        if fresh != Fresh::New
            && let Some(r) = slot.running.iter().rev().find(|r| r.key == *key && Some(r.id) != reject)
        {
            return Step::Wait(r.rx.clone());
        }
        if fresh == Fresh::Reuse {
            return Step::Miss;
        }
        slot.next += 1;
        let id = slot.next;
        let (tx, rx) = watch::channel(None);
        slot.running.push(Running { id, key: key.clone(), rx });
        Step::Lead(Leading { cache: Arc::clone(self), id, tx })
    }
}

struct Leading {
    cache: Arc<ScanCache>,
    id: u64,
    tx: watch::Sender<Option<Shared>>,
}

impl Leading {
    fn finish(self, key: Key, at: Timestamp, out: &Result<Arc<Scan>>) {
        {
            let mut slot = self.cache.slot();
            if let Ok(scan) = out
                && slot.done.as_ref().is_none_or(|d| d.id < self.id)
            {
                slot.done = Some(Done { id: self.id, key, at, scan: Arc::clone(scan) });
            }
        }
        let shared = match out {
            Ok(scan) => Ok(Arc::clone(scan)),
            Err(e) => Err(Arc::new(anyhow!("{e:#}"))),
        };
        self.tx.send_replace(Some(shared));
    }
}

impl Drop for Leading {
    fn drop(&mut self) {
        self.cache.slot().running.retain(|r| r.id != self.id);
    }
}

fn ticket_key(tickets: &[Ticket]) -> Vec<TicketKey> {
    let mut out: Vec<_> =
        tickets.iter().map(|t| (t.label.clone(), t.issue.clone(), t.repo.clone(), t.project.clone())).collect();
    out.sort();
    out
}

#[derive(Default)]
struct Timings {
    flow_reads: Option<Duration>,
    ticket_reads: Option<Duration>,
    body_deps: Option<Duration>,
    source_control: Option<Duration>,
}

impl Timings {
    fn log(&self, total: Duration, with_graph: bool, scoped: bool, failed: bool) {
        let ms = |d: Duration| u64::try_from(d.as_millis()).unwrap_or(u64::MAX);
        let total_ms = ms(total);
        macro_rules! timing {
            ($level:ident) => {
                tracing::$level!(
                    flow_reads_ms = ?self.flow_reads.map(ms),
                    ticket_reads_ms = ?self.ticket_reads.map(ms),
                    resolve_body_dependencies_ms = ?self.body_deps.map(ms),
                    resolve_source_control_ms = ?self.source_control.map(ms),
                    total_ms,
                    with_graph,
                    scoped,
                    failed,
                    "flow: scan took {total_ms}ms"
                )
            };
        }
        if total > SLOW_SCAN {
            timing!(info);
        } else {
            timing!(debug);
        }
    }
}

impl Wf {
    pub(super) async fn flow_scan_shared(&self, fresh: Fresh) -> Result<Option<(Arc<Scan>, Vec<Ticket>, Arc<Config>)>> {
        let mut reject = None;
        let mut churn = 0;
        loop {
            let tickets = self.stored_tickets()?;
            let key_tickets = ticket_key(&tickets);
            let scan = match self.store.flow_writes() {
                Ok(writes) => {
                    let key = Key { writes, tickets: key_tickets.clone() };
                    let (scan, joined) = match self.flow_scans.step(&key, fresh, self.clock.now(), reject) {
                        Step::Miss => return Ok(None),
                        Step::Recent(scan) => (scan, true),
                        Step::Wait(mut rx) => {
                            let shared = match rx.wait_for(Option::is_some).await {
                                Ok(v) => (*v).clone(),
                                Err(_) => continue,
                            };
                            match shared {
                                Some(Ok(scan)) => (scan, true),
                                Some(Err(e)) => return Err(anyhow!("{e:#}")),
                                None => continue,
                            }
                        }
                        Step::Lead(lead) => {
                            let config = self.config();
                            let out =
                                self.flow_scan(config.flow.as_ref(), true, None, &tickets).await.map(|mut scan| {
                                    scan.id = lead.id;
                                    scan.writes = Some(writes);
                                    scan.config = Some(config);
                                    Arc::new(scan)
                                });
                            lead.finish(key, self.clock.now(), &out);
                            (out?, false)
                        }
                    };
                    if joined && !self.links_unchanged(&scan) {
                        reject = Some(scan.id);
                        continue;
                    }
                    scan
                }
                Err(_) if fresh == Fresh::Reuse => return Ok(None),
                Err(_) => {
                    let config = self.config();
                    let mut scan = self.flow_scan(config.flow.as_ref(), true, None, &tickets).await?;
                    scan.config = Some(config);
                    Arc::new(scan)
                }
            };
            let config = scan.config.clone().unwrap_or_else(|| self.config());
            let now = self.stored_tickets()?;
            if ticket_key(&now) == key_tickets {
                return Ok(Some((scan, now, config)));
            }
            if churn == TICKET_CHURN_RETRIES {
                return Ok(Some((scan, tickets, config)));
            }
            churn += 1;
        }
    }

    fn links_unchanged(&self, scan: &Scan) -> bool {
        self.collect_active_source_links_for(&scan.reads.capacity_repos(), &scan.reads.aliases)
            .is_ok_and(|l| format!("{l:?}") == scan.sc.active_links)
    }

    pub(super) async fn flow_scan(
        &self,
        cfg: Option<&FlowConfig>,
        with_graph: bool,
        scope: Option<&ReadScope>,
        tickets: &[Ticket],
    ) -> Result<Scan> {
        let start = Instant::now();
        let mut timings = Timings::default();
        let out = self.flow_scan_stages(cfg, with_graph, scope, tickets, &mut timings).await;
        timings.log(start.elapsed(), with_graph, scope.is_some(), out.is_err());
        out
    }

    async fn flow_scan_stages(
        &self,
        cfg: Option<&FlowConfig>,
        with_graph: bool,
        scope: Option<&ReadScope>,
        tickets: &[Ticket],
        t: &mut Timings,
    ) -> Result<Scan> {
        let mark = Instant::now();
        let mut reads = self.flow_reads(cfg, with_graph, scope).await?;
        t.flow_reads = Some(mark.elapsed());
        let raw = if scope.is_none() { reads.reads.clone() } else { Vec::new() };
        let mark = Instant::now();
        let ticket_reads = self.ticket_reads(&reads, tickets, with_graph).await?;
        reads.ticketed = ticket_reads.ticketed();
        let super::TicketReads { closed, mut extra, .. } = ticket_reads;
        t.ticket_reads = Some(mark.elapsed());
        reads.aliases = self.repo_aliases_snapshot();
        let dismissed = self.store.flow_dismissed_edges()?;
        let mark = Instant::now();
        self.resolve_body_dependencies(&mut reads, &mut extra, with_graph, &dismissed).await?;
        t.body_deps = Some(mark.elapsed());
        let with_file_conflicts = with_graph || cfg.is_some_and(|c| c.serialize_file_conflicts);
        let mark = Instant::now();
        let sc = self
            .resolve_source_control(
                &mut reads,
                &mut extra,
                &closed,
                SourceControlOpts { with_file_conflicts, with_code_deps: with_graph },
                &dismissed,
            )
            .await?;
        t.source_control = Some(mark.elapsed());
        let mut all = reads.reads.clone();
        all.extend(extra);
        self.note_read_titles(&all);
        self.note_issue_nodes(&all);
        self.note_ticket_nodes(tickets, &all, &reads.aliases);
        self.refresh_run_nodes().await;
        Ok(Scan { id: 0, reads, raw, all, closed, sc, dismissed, at: self.now(), writes: None, config: None })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn legacy(label: &str) -> Ticket {
        Ticket {
            label: label.into(),
            thread: None,
            link: None,
            repo: Some("acme/widgets".into()),
            project: Some("widgets".into()),
            issue: None,
            status: "running".into(),
            paused: false,
            node: None,
            binding: None,
        }
    }

    #[test]
    fn legacy_tickets_for_different_issues_key_apart() {
        assert_ne!(ticket_key(&[legacy("widgets#1")]), ticket_key(&[legacy("widgets#2")]));
    }

    #[test]
    fn a_status_change_keeps_the_ticket_key() {
        let mut paused = legacy("widgets#1");
        paused.status = "paused".into();
        paused.paused = true;
        assert_eq!(ticket_key(&[legacy("widgets#1")]), ticket_key(&[paused]));
    }
}
