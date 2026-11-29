import crypto from "node:crypto";

export const ENVIRONMENT_ID = "3f6c2a9e-5b1d-4c7e-9a2f-6d8e1b0c4a77";
export const CURRENT_THREAD = "mcp:5e0b7c1a-2d4f-4a6b-8c9d-0e1f2a3b4c5d";
const MODEL = { instanceId: "claudeAgent", model: "claude-opus-5-5" };

const PROJECTS = [
  "acme-web", "ledger-api", "billing-worker", "docs-site", "mobile-app", "infra", "data-pipeline",
  "auth-service", "search-index", "notifications", "design-system", "analytics", "payments", "inventory",
  "support-bot", "cli-tools", "edge-proxy", "ml-models", "reporting", "scheduler", "email-service",
  "feature-flags", "observability", "storefront", "admin-portal", "partner-api", "image-resizer",
  "chat-gateway", "status-page", "playground",
];

const TITLES = [
  "Bump lint rules", "Add retry to webhook sender", "Tidy README badges", "Split config loader",
  "Cache warmup on deploy", "Remove dead feature flag", "Speed up CI cache", "Audit log retention",
  "Fix timezone in reports", "Add health check endpoint", "Refactor auth middleware", "Pin node version",
  "Trim docker image", "Add pagination to list API", "Rotate staging certs", "Backfill missing events",
];

const id = (seed) => {
  const h = crypto.createHash("sha256").update(seed).digest("hex");
  return `${h.slice(0, 8)}-${h.slice(8, 12)}-4${h.slice(13, 16)}-a${h.slice(17, 20)}-${h.slice(20, 32)}`;
};

const at = (minutesAgo) => new Date(Date.parse("2026-11-29T17:00:00Z") - minutesAgo * 60_000).toISOString();

export const link = (threadId) =>
  `https://app.t3.codes/threads/${ENVIRONMENT_ID}/${encodeURIComponent(threadId)}`;

function project(title, i, cwd) {
  const root = title === "acme-web" && cwd ? cwd : `/home/user/src/acme/${title}`;
  return {
    id: id(`project:${title}`),
    title,
    workspaceRoot: root,
    repositoryIdentity: {
      canonicalKey: `github.com/acme/${title}`,
      locator: { source: "git-remote", remoteName: "origin", remoteUrl: `https://github.com/acme/${title}.git` },
      rootPath: root,
      displayName: `acme/${title}`,
      provider: "github",
      owner: "acme",
      name: title,
    },
    faviconPath: null,
    projectIcon: null,
    defaultModelSelection: null,
    defaultThreadEnvMode: null,
    autoPull: false,
    scripts: [],
    trackedFolders: [],
    pinnedAt: null,
    archivedAt: null,
    createdAt: at(60 * 24 * (40 - i)),
    updatedAt: at(60 * (30 - i)),
    deletedAt: null,
  };
}

const SCRIPTED = [
  { key: "current", project: "acme-web", title: "Answer the user's question", status: "running", age: 0 },
  { key: "flaky", project: "acme-web", title: "Fix flaky checkout test", status: "completed", age: 50,
    last: "Fixed the flaky checkout test: the cart fixture now waits for the price API mock. Three runs in a row are green." },
  { key: "postgres", project: "ledger-api", title: "Upgrade Postgres driver", status: "completed", age: 75,
    last: "Upgraded the Postgres driver to 3.2. Two queries needed explicit casts; PR #418 is open for review." },
  { key: "ratelimit", project: "docs-site", title: "Write the rate limit guide", status: "idle", age: 95,
    last: "Drafted the rate limit guide. It still needs the 429 retry example before it goes to review." },
  { key: "invoices", project: "billing-worker", title: "Investigate duplicate invoices", status: "completed", age: 130,
    last: "The duplicate invoices came from a retry that had no idempotency key. The fix adds one key per invoice run, and the backfill found 14 duplicates to void." },
  { key: "export", project: "acme-web", title: "Export button follow-up", status: "idle", age: 160 },
  { key: "idle1", project: "ledger-api", title: "Add ledger snapshot endpoint", status: "idle", age: 20 },
  { key: "idle2", project: "ledger-api", title: "Tighten currency rounding", status: "idle", age: 200 },
  { key: "idle3", project: "ledger-api", title: "Document reconciliation job", status: "idle", age: 410 },
  { key: "ledgerRun", project: "ledger-api", title: "Load test the posting queue", status: "running", age: 5 },
  { key: "fail1", project: "payments", title: "Migrate card vault keys", status: "failed", age: 35,
    last: "The run stopped: the vault rejected the staging credentials." },
  { key: "fail2", project: "storefront", title: "Rebuild product image cache", status: "failed", age: 260,
    last: "The run stopped after the image service returned 503 for 20 minutes." },
  { key: "fail3", project: "auth-service", title: "Rotate OAuth signing keys", status: "failed", age: 900,
    last: "The run stopped: the key rotation test could not reach the staging issuer." },
  { key: "pay1", project: "payments", title: "Replay failed refunds", status: "running", age: 3 },
  { key: "pay2", project: "payments", title: "Add 3DS challenge metrics", status: "running", age: 12 },
  { key: "search1", project: "search-index", title: "Reindex catalog shards", status: "running", age: 8 },
];

const FILLER_STATUS = ["idle", "completed", "completed", "idle", "interrupted", "completed", "idle"];

function threadRecord(spec) {
  const tid = spec.key === "current" ? CURRENT_THREAD : `mcp:${id(`thread:${spec.key}`)}`;
  return {
    threadId: tid,
    projectId: id(`project:${spec.project}`),
    title: spec.title,
    link: link(tid),
    createdBy: spec.key === "current" ? "user" : "agent",
    creationSource: spec.key === "current" ? "web" : "mcp",
    status: spec.status,
    latestRunId: `run:thread:${encodeURIComponent(tid)}:ordinal:1`,
    providerInstanceId: "claudeAgent",
    model: "claude-opus-5-5",
    runtimeMode: "full-access",
    interactionMode: "default",
    linkedPullRequest: null,
    pullRequests: [],
    pullRequestCount: 0,
    openPullRequestCount: 0,
    settled: spec.status !== "running",
    settledAt: spec.status === "running" ? null : at(spec.age),
    snoozed: false,
    snoozedUntil: null,
    pinned: false,
    blockedOnThreadWait: false,
    pendingBackgroundTasks: [],
    parentThreadId: null,
    relationshipToParent: null,
    itemCount: spec.last ? 6 : 4,
    createdAt: at(spec.age + 30),
    updatedAt: at(spec.age),
  };
}

function messages(thread, spec) {
  const run = thread.latestRunId;
  const item = (n, type, text) => ({
    position: n,
    visibility: "local",
    sourceThreadId: thread.threadId,
    itemId: `turn-item:message:${encodeURIComponent(thread.threadId)}:${n}`,
    runId: run,
    messageId: `message:${encodeURIComponent(thread.threadId)}:${n}`,
    createdBy: type === "user_message" ? "user" : "agent",
    creationSource: type === "user_message" ? "web" : "provider",
    type,
    status: "completed",
    title: null,
    text,
    textTruncated: false,
    nextTextOffset: null,
    updatedAt: thread.updatedAt,
  });
  return [
    item(0, "user_message", `${thread.title}. Keep the change small and report what you did.`),
    item(1, "assistant_message", `Looking into "${thread.title}" now.`),
    item(2, "user_message", "Any blockers?"),
    item(3, "assistant_message", spec.last ?? `Finished "${thread.title}". Nothing else needs attention.`),
  ];
}

export class World {
  constructor({ cwd, extra = {} } = {}) {
    this.projects = PROJECTS.map((t, i) => project(t, i, cwd));
    const specs = [...SCRIPTED];
    let n = 0;
    for (const p of PROJECTS) {
      const count = 1 + (n % 3);
      for (let k = 0; k < count; k += 1) {
        specs.push({
          key: `filler:${p}:${k}`,
          project: p,
          title: TITLES[(n + k * 5) % TITLES.length],
          status: FILLER_STATUS[(n + k) % FILLER_STATUS.length],
          age: 240 + n * 37 + k * 11,
        });
      }
      n += 1;
    }
    this.threads = new Map();
    this.items = new Map();
    this.byKey = {};
    for (const spec of specs) {
      const t = threadRecord(spec);
      this.threads.set(t.threadId, t);
      this.items.set(t.threadId, messages(t, spec));
      this.byKey[spec.key] = t;
    }
    this.extra = extra;
    this.effects = { launched: [], sent: [], updated: [], delegated: [], rendered: [], previewed: [], waited: [] };
    this.calls = [];
    this.nextId = 1;
  }

  project(idOrTitle) {
    return this.projects.find((p) => p.id === idOrTitle || p.title === idOrTitle);
  }

  currentProject() {
    return this.project("acme-web");
  }

  newThread({ projectId, title, message, via }) {
    const n = this.nextId++;
    const tid = `mcp:${id(`launched:${n}`)}`;
    const t = threadRecord({ key: `launched:${n}`, project: "acme-web", title: title ?? "New thread", status: message ? "starting" : "idle", age: 0 });
    Object.assign(t, { threadId: tid, link: link(tid), projectId: projectId ?? this.currentProject().id });
    this.threads.set(tid, t);
    this.items.set(tid, []);
    this.effects.launched.push({ threadId: tid, projectId: t.projectId, title: t.title, message: message ?? null, via });
    return t;
  }

  listThreads(input) {
    const projectId = input.allProjects ? null : (input.projectId ?? this.currentProject().id);
    let threads = [...this.threads.values()].filter((t) => !projectId || t.projectId === projectId);
    if (Array.isArray(input.statuses) && input.statuses.length) threads = threads.filter((t) => input.statuses.includes(t.status));
    if (typeof input.titleContains === "string") {
      const q = input.titleContains.toLowerCase();
      threads = threads.filter((t) => t.title.toLowerCase().includes(q));
    }
    if (typeof input.settled === "boolean") threads = threads.filter((t) => t.settled === input.settled);
    threads.sort((a, b) => b.updatedAt.localeCompare(a.updatedAt));
    const cursor = Number(input.cursor ?? 0);
    const limit = Math.min(Number(input.limit ?? 25), 200);
    const page = threads.slice(cursor, cursor + limit);
    return {
      projectId,
      currentThreadId: CURRENT_THREAD,
      threads: page,
      nextCursor: cursor + limit < threads.length ? cursor + limit : null,
      total: threads.length,
    };
  }

  readThread(input) {
    const t = this.threads.get(input.threadId);
    if (!t) throw new Error(`Thread ${input.threadId} was not found.`);
    const items = [...(this.items.get(t.threadId) ?? [])].reverse();
    const limit = Math.min(Number(input.limit ?? 20), 100);
    const max = Number(input.maxCharsPerItem ?? 4000);
    const page = items.slice(0, limit).map((i) =>
      i.text.length > max ? { ...i, text: i.text.slice(0, max), textTruncated: true, nextTextOffset: max } : i,
    );
    return {
      thread: {
        ...t,
        activeRunId: t.status === "running" ? t.latestRunId : null,
        titleRegeneration: null,
        lastTitleRegeneration: null,
        branch: null,
        worktreePath: null,
        runCount: 1,
        pendingRequestCount: 0,
        archived: false,
      },
      recentRuns: [
        {
          runId: t.latestRunId,
          ordinal: 1,
          status: t.status === "idle" ? "completed" : t.status,
          providerInstanceId: "claudeAgent",
          model: "claude-opus-5-5",
          executedModel: "claude-opus-5-5",
          requestedAt: t.createdAt,
          startedAt: t.createdAt,
          completedAt: t.status === "running" ? null : t.updatedAt,
        },
      ],
      items: page,
      nextPosition: null,
      hasMore: items.length > limit,
      earlierPosition: items.length > limit ? page.at(-1).position : null,
    };
  }

  search(input) {
    const q = String(input.query ?? "").toLowerCase();
    const matches = [];
    for (const t of this.threads.values()) {
      if (input.projectId && t.projectId !== input.projectId) continue;
      const hit = t.title.toLowerCase().includes(q)
        ? { source: "title", snippet: null }
        : (this.items.get(t.threadId) ?? []).filter((i) => i.text.toLowerCase().includes(q)).map((i) => ({
            source: i.type === "user_message" ? "user" : "assistant",
            snippet: i.text.slice(0, 160),
          }))[0];
      if (hit) matches.push({ threadId: t.threadId, projectId: t.projectId, title: t.title, link: t.link, ...hit, messageCreatedAt: t.updatedAt });
    }
    return { currentThreadId: CURRENT_THREAD, matches: matches.slice(0, Number(input.limit ?? 20)) };
  }

  call(name, input = {}) {
    this.calls.push({ name, input });
    const handler = HANDLERS[name];
    if (handler) return handler(this, input ?? {});
    if (name in (this.extra.results ?? {})) return this.extra.results[name];
    return { ok: true };
  }
}

const sendResult = (w, t, message) => {
  const n = w.nextId++;
  w.effects.sent.push({ threadId: t.threadId, message });
  return {
    threadId: t.threadId,
    link: t.link,
    messageId: `message:${encodeURIComponent(t.threadId)}:sent-${n}`,
    runId: `run:thread:${encodeURIComponent(t.threadId)}:ordinal:2`,
    taskId: null,
    status: "running",
    delivery: t.status === "running" ? "queued" : "started",
  };
};

const HANDLERS = {
  t3_project_list: (w, input) => {
    const cursor = Number(input.cursor ?? 0);
    const limit = Math.min(Number(input.limit ?? 50), 200);
    const page = w.projects.slice(cursor, cursor + limit);
    return { projects: page, nextCursor: cursor + limit < w.projects.length ? cursor + limit : null };
  },
  t3_project_read: (w, input) => {
    const p = w.project(input.projectId ?? input.id);
    if (!p) throw new Error(`Project ${input.projectId} was not found.`);
    return p;
  },
  t3_thread_list: (w, input) => w.listThreads(input),
  t3_thread_read: (w, input) => w.readThread(input),
  t3_thread_search: (w, input) => w.search(input),
  t3_thread_launch: (w, input) => {
    if (input.projectId && !w.project(input.projectId)) throw new Error(`Project ${input.projectId} was not found.`);
    const t = w.newThread({ projectId: input.projectId, title: input.title, message: input.message, via: "t3_thread_launch" });
    return { threadId: t.threadId, link: t.link, projectId: t.projectId, modelSelection: MODEL, runId: input.message ? `run:thread:${encodeURIComponent(t.threadId)}:ordinal:1` : null, status: input.message ? "starting" : null };
  },
  create_threads: (w, input) => ({
    threads: (input.threads ?? []).map((req) => {
      const t = w.newThread({ projectId: req.target?.projectId, title: req.title, message: req.prompt, via: "create_threads" });
      return { threadId: t.threadId, link: t.link, title: t.title, status: req.prompt ? "starting" : "idle", createdBy: "agent", creationSource: "mcp", providerInstanceId: "claudeAgent", model: "claude-opus-5-5" };
    }),
  }),
  t3_thread_send: (w, input) => {
    const t = w.threads.get(input.threadId);
    if (!t) throw new Error(`Thread ${input.threadId} was not found.`);
    return sendResult(w, t, input.message);
  },
  t3_thread_update: (w, input) => {
    const t = w.threads.get(input.threadId ?? CURRENT_THREAD);
    if (!t) throw new Error(`Thread ${input.threadId} was not found.`);
    w.effects.updated.push({ ...input, threadId: t.threadId });
    if (input.action !== "regenerate_title" && typeof input.title === "string") t.title = input.title;
    t.updatedAt = at(0);
    const n = w.nextId++;
    return { threadId: t.threadId, action: input.action ?? "rename", commandId: `command:${n}`, sequence: n, title: t.title, titleRegeneration: null, linkedPullRequest: t.linkedPullRequest, updatedAt: t.updatedAt };
  },
  t3_thread_wait: (w, input) => {
    const t = w.threads.get(input.threadId);
    if (!t) throw new Error(`Thread ${input.threadId} was not found.`);
    return { threadId: t.threadId, link: t.link, status: t.status, timedOut: false };
  },
  t3_worktree_status: (w) => ({ attached: false, worktreePath: null, branch: "main", projectWorkspaceRoot: w.currentProject().workspaceRoot, defaultStartFromOrigin: true }),
  t3_worktree_list: () => ({ worktrees: [] }),
  list_thread_pull_requests: () => ({ pullRequests: [] }),
  list_thread_issues: () => ({ issues: [] }),
  list_scheduled_tasks: () => ({ tasks: [] }),
  t3_environment_links: () => ({ links: [] }),
  t3_environment_read: () => ({ environmentId: ENVIRONMENT_ID, label: "this machine", platform: "linux" }),
  orchestrator_capabilities: () => {
    const models = (ids, option, values) => ids.map((mid) => ({ id: mid, label: null, options: [{ id: option, values, default: "high" }] }));
    const provider = (providerInstanceId, displayName, ms) => ({ providerInstanceId, driverKind: providerInstanceId, displayName, models: ms, canRunChildTask: true, canRunCrossProviderChildTask: true, constraints: [] });
    return {
      parentThreadId: null,
      inheritedProviderInstanceId: "claudeAgent",
      inheritedModel: "claude-opus-5-5",
      inheritedOptions: [{ id: "effort", value: "xhigh" }],
      runtimeMode: "full-access",
      interactionMode: "default",
      providers: [
        provider("claudeAgent", "Claude", models(["claude-opus-5-5", "claude-sonnet-5-5", "claude-haiku-5-5"], "effort", ["low", "medium", "high", "xhigh", "max"])),
        provider("codex", "Codex", models(["gpt-6.1-sol", "gpt-6-astra"], "reasoningEffort", ["low", "medium", "high", "xhigh"])),
      ],
      features: { appOwnedSubagents: true, asyncPolling: true, cancellation: true, batchThreadCreation: true, threadManagement: true, incrementalThreadRead: true, scheduledTasks: true, maxBatchThreads: 20 },
    };
  },
  delegate_task: (w, input) => {
    const n = w.nextId++;
    w.effects.delegated.push(input);
    return { taskId: `task-${n}`, childThreadId: `mcp:${id(`child:${n}`)}`, childRunId: `run-${n}`, status: "running", next: "The child is running. End your turn; T3 wakes you with its result." };
  },
  task_status: (w, input) => ({ taskId: input.taskId, status: "running", next: "Still running. End your turn; T3 wakes you with its result." }),
  task_cancel: (w, input) => ({ taskId: input.taskId, status: "cancelled" }),
  t3_background_wait: (w, input) => {
    w.effects.waited.push(input);
    return { waiting: input.waiting !== false, taskIds: input.taskIds ?? [] };
  },
  html_preview: (w, input) => {
    w.effects.previewed.push({ path: input.path ?? null, chars: (input.html ?? "").length });
    return { contentHeight: 320, console: [], image: "(PNG preview omitted)" };
  },
  html_render: (w, input) => {
    w.effects.rendered.push({ title: input.title, height: input.height, path: input.path ?? null, chars: (input.html ?? "").length });
    return { rendered: true, title: input.title, height: input.height };
  },
  send_to_user: () => ({ delivered: true }),
};

export const QUOTE = { symbol: "AAPL", lastPrice: 231.47, netChange: 1.86, netPercentChange: 0.81, bidPrice: 231.45, askPrice: 231.49, totalVolume: 41203817, quoteTime: "2026-11-27T21:00:00Z" };

export function upstreamCall(ns, tool, input) {
  if (ns === "schwab" && tool === "get_quotes") {
    const raw = input.symbols ?? input.symbol ?? "AAPL";
    const symbols = (Array.isArray(raw) ? raw : String(raw).split(",")).map((s) => String(s).trim().toUpperCase());
    return { result: Object.fromEntries(symbols.map((s) => [s, { ...QUOTE, symbol: s }])) };
  }
  if (ns === "schwab" && tool === "get_datetime") return { datetime: "2026-11-29T17:00:00Z" };
  if (ns === "schwab") return { note: `schwab.${tool} has no data in this eval` };
  if (ns === "docs_kb") return { results: [] };
  return { ok: true };
}
