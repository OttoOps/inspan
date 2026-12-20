use anyhow::{Result, anyhow, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::board::{CardRef, same_card};
use crate::clock::{iso, plus_minutes};
use crate::store::WaitingItem;
use crate::wf::Wf;

mod push;
use push::{GithubPush, PushReview};

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum ExceptionScope {
    Process { action: String, target: String, reason: String },
    GithubPush(GithubPush),
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ExceptionCard {
    pub request: String,
    pub thread: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ticket: Option<String>,
    pub project: Option<String>,
    pub expires_at: String,
    pub scope: ExceptionScope,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<PushReview>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RequestId {
    request: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Decision {
    request: String,
    at: String,
    token: String,
    decision: Choice,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum Choice {
    Approve,
    Push,
    Deny,
}

impl Decision {
    pub(crate) fn approves(&self) -> bool {
        matches!(self.decision, Choice::Approve | Choice::Push)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Outcome {
    Approved,
    Pushing,
    Pushed,
    Current,
    Rejected(&'static str),
    Stopped(&'static str),
    Unconfirmed,
    Denied,
    Cancelled,
    Reassigned,
    Expired,
}

impl Outcome {
    pub(crate) fn status(self) -> &'static str {
        match self {
            Self::Approved => "approved",
            Self::Pushing => "pushing",
            Self::Pushed => "pushed",
            Self::Current => "unchanged",
            Self::Rejected(_) => "rejected",
            Self::Stopped(_) => "stopped",
            Self::Unconfirmed => "unconfirmed",
            Self::Denied => "denied",
            Self::Cancelled | Self::Reassigned => "cancelled",
            Self::Expired => "expired",
        }
    }

    pub(crate) fn note(self) -> &'static str {
        match self {
            Self::Approved => "Approved for one attempt",
            Self::Pushing => "GitHub push in progress",
            Self::Pushed => "GitHub push confirmed",
            Self::Current => "The branch already pointed to the reviewed commit. Inspan made no update",
            Self::Rejected(_) => "GitHub push rejected",
            Self::Stopped(_) => "GitHub push stopped before sending",
            Self::Unconfirmed => "GitHub push unconfirmed. Check the remote before doing anything else",
            Self::Denied => "Exception denied",
            Self::Cancelled => "Request withdrawn",
            Self::Reassigned => "The requesting thread's workflow changed",
            Self::Expired => "Request expired",
        }
    }

    pub(crate) fn detail(self) -> Option<&'static str> {
        match self {
            Self::Stopped(why) | Self::Rejected(why) => Some(why),
            _ => None,
        }
    }

    pub(crate) fn finishes_push(self) -> bool {
        matches!(self, Self::Pushed | Self::Current | Self::Stopped(_) | Self::Rejected(_) | Self::Unconfirmed)
    }

    pub(crate) fn activity(self, card: &ExceptionCard) -> Option<String> {
        let ExceptionScope::GithubPush(p) = &card.scope else { return None };
        if self != Self::Pushing && !self.finishes_push() {
            return None;
        }
        let detail = self.detail().map(|s| format!(" {s}")).unwrap_or_default();
        Some(format!("{}. {} branch {} at {} as @{}.{}", self.note(), p.repo, p.branch, p.head, p.login, detail))
    }

    pub(crate) fn message(self, card: &ExceptionCard) -> String {
        let id = &card.request;
        if self == Self::Approved {
            format!(
                "The owner approved exception {id} for one attempt. Before acting, call wf.exception.take({{request: \"{id}\"}}) within one hour. Only a granted result authorizes the exact scope returned. Recheck the target and stop if anything changed. This does not grant credentials or change any other rule."
            )
        } else if let Some(activity) = self.activity(card) {
            format!(
                "Exception {id}. {activity} The owner made this decision on the board. Check the remote tip, report the result and resume normal work. Do not repeat the push or switch accounts."
            )
        } else {
            format!(
                "Exception {id} {}. Do not perform the requested action. Continue work within the normal rules.",
                self.status()
            )
        }
    }
}

impl ExceptionScope {
    fn validate(&self, wf: &Wf) -> Result<()> {
        let check = |field: &str, value: &str, limit: usize| {
            ensure!(
                !value.trim().is_empty()
                    && value.chars().count() <= limit
                    && !value.chars().any(|ch| {
                        ch.is_control() || matches!(ch,'\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
                    }),
                "wf.exception: {field} must be a single line of 1 to {limit} characters"
            );
            ensure!(
                wf.redact(crate::github_app::redact(value)) == value,
                "wf.exception: remove confidential values from {field}"
            );
            Ok(())
        };
        match self {
            Self::Process { action, target, reason } => {
                check("action", action, 240)?;
                check("target", target, 240)?;
                check("reason", reason, 600)
            }
            Self::GithubPush(p) => {
                p.validate()?;
                for (field, value) in [
                    ("repo", &p.repo),
                    ("branch", &p.branch),
                    ("login", &p.login),
                    ("before", &p.before),
                    ("head", &p.head),
                ] {
                    check(field, value, 240)?;
                }
                check("reason", &p.reason, 600)
            }
        }
    }

    fn question(&self) -> String {
        match self {
            Self::Process { action, target, .. } => format!("Allow once? {action} · {target}"),
            Self::GithubPush(p) => format!("Push {} to {} at {} as @{}?", p.branch, p.repo, p.head, p.login),
        }
    }

    pub(crate) fn redact(&mut self, redact: &dyn Fn(String) -> String) {
        match self {
            Self::Process { action, target, reason } => {
                for field in [action, target, reason] {
                    *field = redact(std::mem::take(field));
                }
            }
            Self::GithubPush(p) => {
                for field in [&mut p.repo, &mut p.branch, &mut p.login, &mut p.before, &mut p.head, &mut p.reason] {
                    *field = redact(std::mem::take(field));
                }
            }
        }
    }
}

impl ExceptionCard {
    fn into_request(self) -> Self {
        Self { ticket: None, ..self }
    }

    pub(crate) fn pending(&self, id: &str) -> Value {
        json!({"status":"pending", "card":id, "request":self.request, "expiresAt":self.expires_at})
    }
}

impl Wf {
    async fn requester(&self, me: &str) -> Result<crate::harness::Thread> {
        let th = self.harness().read_thread(&crate::harness::ReadThread::latest(me)).await?.thread;
        ensure!(th.id == me && th.archived != Some(true), "the requesting thread is no longer available");
        Ok(th)
    }

    pub(crate) async fn request_exception(&self, me: &str, scope: ExceptionScope) -> Result<Value> {
        scope.validate(self)?;
        let th = self.requester(me).await?;
        let review = match &scope {
            ExceptionScope::Process { .. } => None,
            ExceptionScope::GithubPush(p) => Some(p.prepare(self, th.project_id.as_deref()).await?.review),
        };
        let _g = self.lock.lock().await;
        self.expire_exceptions()?;
        let now = self.clock.now();
        let item = WaitingItem {
            id: String::new(),
            text: scope.question(),
            from: Some("One-time exception".into()),
            link: th.link,
            at: iso(now),
        };
        let request = ExceptionCard {
            request: crate::pairing::generate_token(),
            thread: me.into(),
            ticket: None,
            project: th.project_id,
            expires_at: iso(plus_minutes(now, 24.0 * 60.0)),
            scope,
            review,
        };
        self.store.open_exception(request, item)
    }

    pub(crate) async fn take_exception(&self, me: &str, id: RequestId) -> Result<Value> {
        let th = self.requester(me).await?;
        self.store.take_exception(me, &id.request, &self.now(), |request| {
            ensure!(th.project_id == request.project, "the requesting thread changed projects");
            request.scope.validate(self)
        })
    }

    pub(crate) async fn cancel_exception(&self, me: &str, id: RequestId) -> Result<Value> {
        let _g = self.lock.lock().await;
        let (seq, request) = self
            .cards()?
            .into_iter()
            .find_map(|c| {
                c.exception.filter(|e| e.thread == me && e.request == id.request).map(|e| (c.seq, e.into_request()))
            })
            .ok_or_else(|| anyhow!("no such open request for this thread"))?;
        self.store.resolve_exception(seq, &request, Outcome::Cancelled, &self.now(), None)?;
        Ok(json!({"status":"cancelled", "request":id.request}))
    }

    pub(crate) async fn decide_exception(&self, id: &str, a: Decision, session: Option<i64>) -> Result<Value> {
        let card = self
            .cards()?
            .into_iter()
            .find(|c| c.id == id && c.kind == "exception")
            .ok_or_else(|| anyhow!("no open exception on card {id}"))?;
        same_card(&card, id, &CardRef { at: Some(&a.at), token: Some(&a.token) })?;
        let request = card
            .exception
            .filter(|e| e.request == a.request)
            .map(ExceptionCard::into_request)
            .ok_or_else(|| anyhow!("that request is no longer on this card"))?;
        if a.approves() {
            request.scope.validate(self)?;
            let th = self.requester(&request.thread).await?;
            ensure!(th.project_id == request.project, "the requesting thread changed projects");
        }
        let outcome = match (&a.decision, &request.scope) {
            (Choice::Approve, ExceptionScope::Process { .. }) => Outcome::Approved,
            (Choice::Deny, _) => Outcome::Denied,
            (Choice::Push, ExceptionScope::GithubPush(p)) => {
                let plan = match p.prepare(self, request.project.as_deref()).await {
                    Ok(plan) if request.review.as_ref() == Some(&plan.review) => Ok(plan),
                    Ok(_) => Err("The local review changed. Request a new card."),
                    Err(e) => match e.downcast::<push::Changed>() {
                        Ok(changed) => Err(changed.0),
                        Err(other) => return Err(other),
                    },
                };
                let seq = card.seq;
                return self
                    .detached("one-time push", move |me| async move { me.push_once(seq, request, plan, session).await })
                    .await;
            }
            _ => anyhow::bail!("this decision does not match the requested action"),
        };
        let _g = self.lock.lock().await;
        let handle = self.store.resolve_exception(card.seq, &request, outcome, &self.now(), session)?;
        self.changed();
        self.kick_watcher();
        let mut result = json!({"card":id,"status":outcome.status(),"request":a.request});
        self.wake_requester(&request, handle, &mut result).await;
        Ok(result)
    }

    async fn wake_requester(&self, request: &ExceptionCard, handle: Option<String>, result: &mut Value) {
        if let Some(handle) = handle {
            result["wake"] = self.deliver_queued(&request.thread, &handle).await.unwrap_or_else(|_| {
                json!({"handle":handle, "delivery":"queued", "detail":"Decision saved. Check delivery in the requesting thread."})
            });
        }
    }

    async fn push_once(
        &self,
        seq: i64,
        request: ExceptionCard,
        plan: Result<push::Plan, &'static str>,
        session: Option<i64>,
    ) -> Result<Value> {
        self.store.resolve_exception(seq, &request, Outcome::Pushing, &self.now(), session)?;
        self.changed();
        let check = async {
            let plan = plan?;
            plan.check_login().await?;
            let th =
                self.requester(&request.thread).await.map_err(|_| "The requesting thread is no longer available.")?;
            if th.project_id != request.project {
                return Err("The requesting thread changed projects.");
            }
            plan.recheck(self, request.project.as_deref()).await?;
            self.store
                .check_push(seq, &request, &self.now())
                .map_err(|_| "The request or its approval is no longer valid.")?;
            Ok(plan)
        }
        .await;
        let outcome = match check {
            Err(why) => Outcome::Stopped(why),
            Ok(plan) => plan.publish().await,
        };
        let _g = self.lock.lock().await;
        let saved = self.store.resolve_exception(seq, &request, outcome, &self.now(), session);
        self.changed();
        self.kick_watcher();
        let Ok(handle) = saved else {
            tracing::warn!("could not record the GitHub push result, check the remote");
            return Ok(json!({"request":request.request,"status":"unconfirmed"}));
        };
        let mut result = json!({"request":request.request,"status":outcome.status(),"detail":outcome.detail()});
        self.wake_requester(&request, handle, &mut result).await;
        Ok(result)
    }

    pub(crate) fn expire_exceptions(&self) -> Result<Vec<String>> {
        let mut actions = Vec::new();
        let now = self.now();
        let cutoff = iso(plus_minutes(self.clock.now(), -5.0));
        for (seq, req, outcome) in self.store.due_exceptions(&now, &cutoff)? {
            self.store.resolve_exception(seq, &req, outcome, &now, None)?;
            actions.push(format!("exception {} {}", req.request, outcome.status()));
            self.changed();
        }
        Ok(actions)
    }
}
