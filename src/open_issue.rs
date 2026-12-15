use anyhow::{Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::board::{BOARD, Blocker, Card, LaunchArgs, NewCard, parse_github_issue_only};
use crate::store::Link;
use crate::wf::{WATCHER, Wf};

pub const CLOSED_IT: &str = "closed it";
pub const LAUNCH_AGAIN: &str = "launch again";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct OpenIssue {
    pub issue: String,
    pub ticket: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub node: Option<String>,
}

pub enum IssueAt {
    Open,
    Closed,
    Other,
    Unknown,
}

#[derive(Default)]
pub struct Settled {
    pub status: Option<Value>,
    pub open_issue: Option<Value>,
}

fn issue_key(issue: &str) -> Option<String> {
    let parsed = parse_github_issue_only(issue)?;
    let (owner, repo, number) = parsed.github_parts()?;
    Some(format!("{owner}/{repo}#{number}"))
}

fn same_issue(card: &Card, key: &str, node: Option<&str>) -> bool {
    card.open_issue
        .as_ref()
        .is_some_and(|o| o.issue.eq_ignore_ascii_case(key) && o.node.as_deref().zip(node).is_none_or(|(a, b)| a == b))
}

impl Wf {
    pub(crate) fn same_ticket_close(&self, ln: &Link) -> Result<bool> {
        Ok(self.store.link_get(&ln.child)?.is_some_and(|cur| cur.closed && cur.binding == ln.binding))
    }

    pub(crate) async fn open_issue_card(&self, ln: &Link, issue: &str, node: Option<&str>) -> Result<Option<Value>> {
        let key = issue_key(issue).ok_or_else(|| anyhow!("{issue} is not a GitHub issue"))?;
        let (repo, number) = key.rsplit_once('#').unwrap_or((&key, ""));
        let url = format!("https://github.com/{repo}/issues/{number}");
        let how = match ln.closed_how.as_deref() {
            Some("handoff") => "handed off",
            _ => "closed",
        };
        let label = ln.label.lines().next().unwrap_or_default().trim();
        let body = format!(
            "**ACTION NEEDED:** {key} is still open ({url}): close it and reply \"{CLOSED_IT}\", or reply what \
             remains\n\n\
             Ticket {label} {how}, but no pull request closed {key}, so a flow run that holds it waits on it. \
             inspan never closes an issue for you.\n\
             - \"{CLOSED_IT}\": inspan checks that {key} is closed, then settles this card and the issue's Status.\n\
             - \"{LAUNCH_AGAIN}\": launches a new ticket for {key} to finish it.\n\
             - Any other reply: launches a new ticket for {key} with your reply as what remains.",
        );
        let _g = self.lock.lock().await;
        if !self.same_ticket_close(ln)? {
            return Ok(None);
        }
        self.resolve_cards(|c| same_issue(c, &key, node), "superseded by a newer open-issue card")?;
        let handle = self.store.msg_new(WATCHER, BOARD, "report", &body, &self.now())?;
        let added = self.card_add_about_issue(
            NewCard {
                kind: "report",
                label: Some(&ln.label),
                ticket: None,
                link: ln.link.as_deref(),
                body: &body,
                handle: Some(&handle),
                options: Some(vec![CLOSED_IT.into(), LAUNCH_AGAIN.into()]),
                pr: None,
                approval: None,
                offer: None,
                worker: None,
                blocker: Blocker::default(),
                escalation: None,
                watch: None,
            },
            &OpenIssue { issue: key.clone(), ticket: ln.child.clone(), node: node.map(String::from) },
        );
        let id = match added {
            Ok(id) => id,
            Err(e) => {
                let feed = format!(
                    "{key} is still open on GitHub after its ticket {label} {how}, and its card could not be added \
                     ({e:#}). Close {key}, or launch it again for what remains: {url}"
                );
                self.store.msg_new(&ln.child, BOARD, "event", &feed, &self.now())?;
                self.changed();
                return Err(e);
            }
        };
        Ok(Some(json!({"issue": key, "card": id})))
    }

    pub(crate) async fn resolve_open_issue_cards(
        &self,
        issue: &str,
        node: Option<&str>,
        close: Option<&Link>,
    ) -> Result<Vec<String>> {
        let Some(key) = issue_key(issue) else { return Ok(Vec::new()) };
        let _g = self.lock.lock().await;
        if let Some(ln) = close
            && !self.same_ticket_close(ln)?
        {
            return Ok(Vec::new());
        }
        self.resolve_cards(|c| same_issue(c, &key, node), "the issue is closed")
    }

    pub(crate) async fn answer_open_issue(&self, card: &Card, open: &OpenIssue, text: &str) -> Result<Value> {
        let issue = open.issue.as_str();
        if text.eq_ignore_ascii_case(CLOSED_IT) {
            let (status, at) = self.settle_closed_status(issue, open.node.as_deref(), None).await;
            match at {
                IssueAt::Open => {
                    bail!("{issue} is still open on GitHub; close it there, then answer \"{CLOSED_IT}\" again")
                }
                IssueAt::Other => bail!(
                    "{issue} now names a different GitHub issue than the one its ticket worked, so inspan changed \
                     nothing; dismiss this card and check the issue by hand"
                ),
                IssueAt::Unknown => bail!("inspan could not read {issue} on GitHub; try again"),
                IssueAt::Closed => {}
            }
            self.settle_card(card, &format!("answered: {CLOSED_IT}")).await?;
            let resolved = self.resolve_open_issue_cards(issue, open.node.as_deref(), None).await?;
            let mut out = json!({"card": card.id, "issue": issue, "closed": true, "resolved": resolved});
            if let Some(v) = status {
                out["issueStatus"] = v;
            }
            return Ok(out);
        }
        if text.trim_end().ends_with('?') {
            bail!(
                "card {}'s ticket has finished, so no thread can answer a question; reply \"{CLOSED_IT}\", \
                 \"{LAUNCH_AGAIN}\", or what remains of {issue}",
                card.id
            );
        }
        let note = (!text.eq_ignore_ascii_case(LAUNCH_AGAIN)).then(|| text.to_string());
        let ln = self.store.link_get(&open.ticket).ok().flatten();
        let identity = ln.as_ref().map(|l| &l.identity);
        let args = LaunchArgs {
            issue: issue.to_string(),
            parent_issue: identity.and_then(|i| i.parent_issue.clone()),
            part: None,
            project: ln.as_ref().and_then(|l| l.project.clone()),
            title: None,
            model: None,
            effort: None,
            profile: ln.as_ref().and_then(|l| l.profile.clone()),
            node: open.node.clone(),
            note: note.clone(),
        };
        let launch = self.launch_ticket(args).await?;
        if launch["ok"] == false && launch["pending"] != true {
            bail!("launching {issue} again failed: {}", launch["error"].as_str().unwrap_or("see the launch result"));
        }
        self.settle_card(card, &format!("answered: {text}")).await?;
        let mut out = json!({"card": card.id, "issue": issue, "launch": launch});
        if let Some(n) = note {
            out["note"] = json!(n);
        }
        Ok(out)
    }

    async fn settle_card(&self, card: &Card, note: &str) -> Result<()> {
        let _g = self.lock.lock().await;
        if self.store.waiting_resolve_seq(BOARD, card.seq, Some(note), &self.now())? {
            self.changed();
        }
        Ok(())
    }
}
