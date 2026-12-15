import { expect, test, type Page, type Request } from "@playwright/test";
import { boardState, fromMenu, gateCards, liveStream, menuItem, serveBoard, watchCsp } from "./board";

const DEFAULTS = {
  board: { feed: 200, undoSecs: 5, openLinks: "desktop", remote: { mode: "off", allowUsers: [], requirePairing: false, settingsUsers: [] } },
  maxTicketsTotal: 6,
  maxConcurrentRuns: 4,
  link: { down: 10, miss: 3, stall: 30 },
  wake: ["event", "gate"],
  deny: [],
  upstreams: [],
};
const FILE = { board: { feed: 150 }, maxConcurrentRuns: 8 };
const SETTINGS = { path: "/home/me/.config/inspan/config.json", revision: "r1", file: FILE, values: FILE, defaults: DEFAULTS, running: FILE, restart: null, errors: [] };
const MODELS = {
  instanceLabels: { "codex-a": "Codex A" },
  providers: [{ id: "codex-a", driver: "codex", models: [{ id: "gpt-5", efforts: ["low", "high"] }] }],
  pools: [],
  ticket: { mode: "model", instanceId: "codex-a", provider: "codex-a", model: "gpt-5", effort: "high", source: "default" },
  worker: null,
  ask: { mode: "model", instanceId: "codex-a", provider: "codex-a", model: "gpt-5", source: "default" },
};
const WORKFLOW = {
  configPath: "/home/me/.config/inspan/config.json",
  configError: null,
  configProblems: [],
  slots: {
    review: { set: true, value: "code-review", line: "review: code-review [user]" },
    passes: { set: false, value: [], line: "passes: none" },
    credentials: { set: false, value: [], line: "credentials: none" },
    delivery: { set: false, value: "merge", line: "delivery: merge" },
    reviewer: {
      set: false,
      value: null,
      line: "model reviewer: unset (the review skill's own default) [default]",
      skillDefault: "gpt-6.2-sol effort high on codex",
    },
    reviewArgs: { set: false, value: null, line: "args: none [user]", skill: "code-review" },
  },
  skills: [{ name: "code-review" }, { name: "sol-loop" }],
  repoOverrides: [],
};

let violations: (() => Promise<string[]>) | null = null;

test.beforeEach(async ({ page }) => {
  violations = await watchCsp(page);
});

test.afterEach(async ({}, testInfo) => {
  if (!violations || testInfo.status === "skipped") return;
  const seen = await violations();
  violations = null;
  expect(seen).toEqual([]);
});

type Sent = { method: string; path: string; body: unknown }[];
const record = (sent: Sent, req: Request) => sent.push({ method: req.method(), path: new URL(req.url()).pathname, body: req.postDataJSON() });

async function serve(page: Page) {
  const sent: Sent = [];
  await serveBoard(page, boardState());
  await page.route(/\/api\/models(\/\w+)?$/, (route) => {
    if (route.request().method() === "GET") return route.fulfill({ status: 200, json: MODELS });
    record(sent, route.request());
    return route.fulfill({ status: 200, json: { ...MODELS, ticket: { ...MODELS.ticket, effort: "low", source: "user" } } });
  });
  await page.route(/\/api\/settings$/, (route) => {
    if (route.request().method() === "GET") return route.fulfill({ status: 200, json: SETTINGS });
    record(sent, route.request());
    return route.fulfill({ status: 200, json: { revision: "r2", restart: ["maxConcurrentRuns"], warnings: [] } });
  });
  await page.route(/\/api\/settings\/pools$/, (route) => route.fulfill({ status: 200, json: { pools: [] } }));
  await page.route(/\/api\/settings\/workflow(\/\w+)?$/, (route) => {
    if (route.request().method() !== "GET") record(sent, route.request());
    return route.fulfill({ status: 200, json: WORKFLOW });
  });
  return sent;
}

async function section(page: Page, isMobile: boolean, name: string, value: string) {
  const dlg = page.getByRole("dialog", { name: "Settings" });
  if (isMobile) await dlg.getByRole("combobox", { name: "Settings section" }).selectOption(value);
  else await dlg.getByRole("tab", { name, exact: true }).click();
}

test("saves a ticket model, a service setting and a workflow slot from Settings", async ({ page, isMobile }) => {
  const sent = await serve(page);
  await page.goto("./");
  const open = page.getByRole("button", { name: "Menu", exact: true });
  await fromMenu(page, "Settings");
  const dlg = page.getByRole("dialog", { name: "Settings" });
  await expect(dlg).toBeVisible();
  await expect(dlg.getByText("/home/me/.config/inspan/config.json").first()).toBeVisible();

  const ticket = dlg.getByRole("region", { name: "Ticket launches" });
  await ticket.getByRole("combobox", { name: "Effort" }).selectOption("low");
  await ticket.getByRole("button", { name: "Save ticket model" }).click();
  await expect(ticket.getByText("Saved.")).toBeVisible();
  expect(sent.find((s) => s.path === "/api/models/ticket")).toEqual({
    method: "PUT",
    path: "/api/models/ticket",
    body: { mode: "model", provider: "codex-a", model: "gpt-5", effort: "low" },
  });

  await section(page, isMobile, "Board", "board");
  const feed = dlg.getByRole("spinbutton", { name: "Activity feed" });
  await feed.fill("120");
  await expect(dlg.getByRole("status").filter({ hasText: "Unsaved changes" })).toBeVisible();
  await dlg.getByRole("button", { name: "Save settings" }).click();
  await expect(dlg.getByRole("status").filter({ hasText: "Saved. Waiting for a restart: maxConcurrentRuns." })).toBeVisible();
  const put = sent.find((s) => s.path === "/api/settings");
  expect(put?.method).toBe("PUT");
  expect(put?.body).toMatchObject({ revision: "r1", file: { board: { feed: 120 }, maxConcurrentRuns: 8 } });

  await section(page, isMobile, "Workflow", "workflow");
  const review = dlg.getByRole("region", { name: "Review" });
  await review.getByRole("combobox", { name: "Reviewer" }).selectOption("sol-loop");
  await review.getByRole("button", { name: "Save review", exact: true }).click();
  await expect.poll(() => sent.find((s) => s.path === "/api/settings/workflow/review")).toEqual({
    method: "PUT",
    path: "/api/settings/workflow/review",
    body: { value: "sol-loop" },
  });

  await expect(review.getByText("model reviewer: unset (the review skill's own default) [default]")).toBeVisible();
  const reviewer = review.getByRole("group", { name: "Reviewer model" });
  await reviewer.getByRole("button", { name: "Add reviewer" }).click();
  await reviewer.getByRole("group", { name: "Reviewer 1" }).getByRole("combobox", { name: "Effort" }).selectOption("low");
  await reviewer.getByRole("button", { name: "Save reviewer model" }).click();
  await expect.poll(() => sent.find((s) => s.path === "/api/settings/workflow/reviewer")).toEqual({
    method: "PUT",
    path: "/api/settings/workflow/reviewer",
    body: { value: [{ mode: "model", provider: "codex-a", model: "gpt-5", effort: "low" }] },
  });

  const args = review.getByRole("group", { name: "Review arguments" });
  await args.getByRole("textbox", { name: "Arguments" }).fill("--strict");
  await args.getByRole("button", { name: "Save review arguments" }).click();
  await expect.poll(() => sent.find((s) => s.path === "/api/settings/workflow/reviewArgs")).toEqual({
    method: "PUT",
    path: "/api/settings/workflow/reviewArgs",
    body: { value: { skill: "code-review", args: "--strict" } },
  });

  await page.keyboard.press("Escape");
  await expect(dlg).toBeHidden();
  await expect(open).toBeFocused();
});

test("adds a per-repo override from Settings > Workflow", async ({ page, isMobile }) => {
  const sent = await serve(page);
  const withRepos = {
    ...WORKFLOW,
    modelsRev: 4,
    modelsSession: "s1",
    repoOverrides: [{ slot: "passes", source: ".inspan.json", layer: "repo", title: "widgets", repo: "acme/widgets", line: "passes: sol-loop [.inspan.json]" }],
    shadowedOverrides: [],
    userRepos: [{ key: "acme/gizmo", value: { passes: "code-review" }, errors: [{ slot: "passes", error: 'workflow.json.repos["acme/gizmo"].passes: must be a list' }] }],
    repoChoices: [
      { key: "acme/widgets", title: "widgets", kind: "project" },
      { key: "acme/gadgets", title: null, kind: "ticket" },
    ],
  };
  await page.route(/\/api\/settings\/workflow$/, (route) => route.fulfill({ status: 200, json: withRepos }));
  await page.route(/\/api\/settings\/workflow\/repos\/\w+$/, (route) => {
    record(sent, route.request());
    return route.fulfill({ status: 200, json: { ...withRepos, modelsRev: 5 } });
  });
  await page.goto("./");
  await fromMenu(page, "Settings");
  const dlg = page.getByRole("dialog", { name: "Settings" });
  await section(page, isMobile, "Workflow", "workflow");
  const passes = dlg.getByRole("region", { name: "Passes" });
  await passes.getByText("Per-repo overrides (2)").click();
  await expect(passes.getByText('workflow.json.repos["acme/gizmo"].passes: must be a list')).toBeVisible();
  await expect(passes.getByText(".inspan.json (read-only)")).toBeVisible();
  await passes.getByRole("button", { name: "Add override" }).click();
  const editor = passes.getByRole("group", { name: "Add a repository override" });
  await editor.getByRole("combobox", { name: "Repository" }).selectOption("acme/gadgets");
  await editor.getByRole("combobox", { name: "Pass to add" }).selectOption("sol-loop");
  await editor.getByRole("button", { name: "Add pass" }).click();
  await editor.getByRole("button", { name: "Save override" }).click();
  await expect.poll(() => sent.find((s) => s.path === "/api/settings/workflow/repos/passes")).toEqual({
    method: "PUT",
    path: "/api/settings/workflow/repos/passes",
    body: { repo: "acme/gadgets", value: ["sol-loop"], rev: 4, session: "s1" },
  });
  await expect(passes.getByText("Saved the passes override for acme/gadgets.")).toBeVisible();
});

test("edits tiers and repo role bindings from Settings > Workflow", async ({ page, isMobile }) => {
  const sent = await serve(page);
  const modelsWithPool = {
    ...MODELS,
    pools: [{ name: "opus", driver: "claudeAgent", model: "claude-opus-5-5", effort: "high", strategy: "round-robin", members: [{ instanceId: "claude-a" }] }],
  };
  let rev = 4;
  let tiers: Record<string, unknown>[] = [
    {
      name: "senior",
      builtin: true,
      set: false,
      editable: true,
      value: null,
      default: { model: "claude-opus-5-5", effort: "high" },
      defaultLine: "claude-opus-5-5 effort high",
      source: "built-in tier",
      target: "claude-opus-5-5 effort high",
      line: "claude-opus-5-5 effort high",
      problems: [],
    },
    {
      name: "mid",
      builtin: true,
      set: false,
      editable: true,
      value: null,
      default: { model: "claude-sonnet-5-5" },
      defaultLine: "claude-sonnet-5-5",
      source: "built-in tier",
      target: "claude-sonnet-5-5",
      line: "claude-sonnet-5-5",
      problems: [],
    },
    {
      name: "fast",
      builtin: true,
      set: false,
      editable: true,
      value: null,
      default: { model: "claude-haiku-5-5" },
      defaultLine: "claude-haiku-5-5",
      source: "built-in tier",
      target: "claude-haiku-5-5",
      line: "claude-haiku-5-5",
      problems: [],
    },
  ];
  let roles: Record<string, unknown>[] = [
    {
      projectId: "p-widgets",
      title: "Widgets",
      repo: "acme/widgets",
      key: "acme/widgets",
      editable: true,
      catalog: ".inspan.json",
      roles: [
        {
          role: "design",
          description: "System architect",
          side: "worker",
          needs: ["long-context"],
          tier: "senior",
          seats: 1,
          minFamilies: 1,
          binding: null,
          source: "default",
          via: "models.worker",
          target: "gpt-5 effort high on codex-a",
          line: "role design: worker side, tier senior; models.worker: gpt-5 effort high on codex-a [default]",
          info: ["role design: the built-in default for tier senior cannot run, so it resolves through models.worker"],
          problems: ["role design: needs long-context"],
          warnings: [],
        },
      ],
      unusedBindings: [
        {
          role: "legacy",
          binding: { tier: "fast" },
          editable: true,
          unused: true,
          warning: 'workflow.json.repos["acme/widgets"].roles.legacy: .inspan.json declares no role \'legacy\', so this binding is unused',
          problems: [],
        },
      ],
      problems: [],
    },
  ];
  const currentView = () => ({ ...WORKFLOW, modelsRev: rev, modelsSession: "s1", tiers, tiersProblems: [], roles });

  await page.route(/\/api\/models$/, (route) => route.fulfill({ status: 200, json: modelsWithPool }));
  await page.route(/\/api\/settings\/workflow$/, (route) => route.fulfill({ status: 200, json: currentView() }));
  await page.route(/\/api\/settings\/workflow\/tiers$/, (route) => {
    record(sent, route.request());
    const body = route.request().postDataJSON() as { tier: string; value?: unknown };
    rev += 1;
    if (route.request().method() === "PUT" && body.tier === "deep") {
      tiers = [
        ...tiers,
        {
          name: "deep",
          builtin: false,
          set: true,
          editable: true,
          value: { pool: "opus" },
          default: null,
          defaultLine: null,
          source: "user tier",
          target: "pool opus",
          line: "pool opus",
          problems: [],
        },
      ];
    }
    return route.fulfill({ status: 200, json: currentView() });
  });
  await page.route(/\/api\/settings\/workflow\/repos\/roles$/, (route) => {
    record(sent, route.request());
    const body = route.request().postDataJSON() as { repo: string; role: string; value?: unknown };
    rev += 1;
    if (route.request().method() === "PUT" && body.role === "design") {
      roles = [
        {
          ...roles[0],
          roles: [
            {
              ...(roles[0]!.roles as Record<string, unknown>[])[0],
              binding: { tier: "deep" },
              source: "user tier",
              via: "tiers.deep",
              target: "pool opus",
              info: [],
              problems: [],
            },
          ],
        },
      ];
    } else if (route.request().method() === "DELETE" && body.role === "legacy") {
      roles = [{ ...roles[0], unusedBindings: [] }];
    }
    return route.fulfill({ status: 200, json: currentView() });
  });

  await page.goto("./");
  await fromMenu(page, "Settings");
  const dlg = page.getByRole("dialog", { name: "Settings" });
  await section(page, isMobile, "Workflow", "workflow");

  // Add a custom tier pointing at pool "opus".
  const tiersSec = dlg.getByRole("region", { name: "Tiers" });
  await expect(tiersSec.getByText("claude-opus-5-5 effort high")).toBeVisible();
  await tiersSec.getByRole("button", { name: "Add tier" }).click();
  const tierEd = tiersSec.getByRole("group", { name: "Add a custom tier" });
  await tierEd.getByRole("textbox", { name: "Tier name" }).fill("deep");
  await tierEd.getByRole("button", { name: "Pool" }).click();
  await tierEd.getByRole("button", { name: "Save tier" }).click();
  await expect.poll(() => sent.find((s) => s.path === "/api/settings/workflow/tiers")).toEqual({
    method: "PUT",
    path: "/api/settings/workflow/tiers",
    body: { tier: "deep", value: { mode: "pool", pool: "opus" }, rev: 4, session: "s1" },
  });
  await expect(tiersSec.getByText("Saved tier deep.")).toBeVisible();

  // Inspect declared role metadata, fallback info, doctor problem, and bind it to the new "deep" tier.
  const rolesSec = dlg.getByRole("region", { name: "Roles" });
  await expect(rolesSec.getByText("System architect")).toBeVisible();
  await expect(rolesSec.getByText("Fallback to models.worker")).toBeVisible();
  await expect(rolesSec.getByText("role design: needs long-context")).toBeVisible();
  await rolesSec.getByRole("button", { name: "Bind role design for acme/widgets" }).click();
  const roleEd = rolesSec.getByRole("group", { name: "Edit role design for acme/widgets" });
  await roleEd.getByRole("button", { name: "Tier" }).click();
  await roleEd.getByRole("combobox", { name: "Tier" }).selectOption("deep");
  await roleEd.getByRole("button", { name: "Save role binding" }).click();
  await expect.poll(() => sent.find((s) => s.path === "/api/settings/workflow/repos/roles" && s.method === "PUT")).toEqual({
    method: "PUT",
    path: "/api/settings/workflow/repos/roles",
    body: { repo: "acme/widgets", role: "design", value: { tier: "deep" }, rev: 5, session: "s1" },
  });
  await expect(rolesSec.getByText("Saved role design for acme/widgets.")).toBeVisible();
  await expect(rolesSec.getByText("user tier · via tiers.deep")).toBeVisible();

  // Clear the unused legacy binding.
  await rolesSec.getByRole("button", { name: "Clear binding legacy for acme/widgets" }).click();
  await expect.poll(() => sent.find((s) => s.path === "/api/settings/workflow/repos/roles" && s.method === "DELETE")).toEqual({
    method: "DELETE",
    path: "/api/settings/workflow/repos/roles",
    body: { repo: "acme/widgets", role: "legacy", rev: 6, session: "s1" },
  });
  await expect(rolesSec.getByText("Cleared role legacy for acme/widgets.")).toBeVisible();
});

test("asks before discarding unsaved settings", async ({ page, isMobile }) => {
  await serve(page);
  await page.goto("./");
  await fromMenu(page, "Settings");
  const dlg = page.getByRole("dialog", { name: "Settings" });
  await section(page, isMobile, "Board", "board");
  await dlg.getByRole("spinbutton", { name: "Activity feed" }).fill("90");
  await page.keyboard.press("Escape");
  const confirm = dlg.getByRole("group", { name: "Discard your unsaved changes?" });
  await expect(confirm).toBeVisible();
  await confirm.getByRole("button", { name: "Keep editing" }).click();
  await expect(dlg.getByRole("spinbutton", { name: "Activity feed" })).toHaveValue("90");
  await dlg.getByRole("button", { name: "Close" }).click();
  await dlg.getByRole("button", { name: "Discard and close" }).click();
  await expect(dlg).toBeHidden();
});

test("opens the model pickers from the Launch drawer's Change link", async ({ page }) => {
  await serve(page);
  await page.goto("./");
  await page.keyboard.press("l");
  await page.getByRole("button", { name: "Change the launch model in Settings" }).click();
  const dlg = page.getByRole("dialog", { name: "Settings" });
  await expect(dlg.getByRole("region", { name: "Ticket launches" }).getByRole("button", { name: "Specific model" })).toBeFocused();
});

test("notifies on a new card once the board is hidden and notifications are on", async ({ page, context }) => {
  await context.grantPermissions(["notifications"]);
  await page.addInitScript(() => {
    const shown: { title: string; body: string; tag: string }[] = [];
    class FakeNotification {
      static permission = "granted";
      static requestPermission = async () => "granted";
      constructor(title: string, opts: { body: string; tag: string }) {
        shown.push({ title, body: opts.body, tag: opts.tag });
      }
    }
    Object.assign(window, { Notification: FakeNotification, __shown: shown });
    Object.defineProperty(document, "hidden", { configurable: true, get: () => true });
  });
  await serve(page);
  const emit = await liveStream(page, boardState(gateCards(1)));
  await page.goto("./");
  await expect(await menuItem(page, "Notifications on")).toHaveAttribute("aria-disabled", "true");
  await page.keyboard.press("Escape");
  await emit(boardState(gateCards(2)));
  await expect.poll(() => page.evaluate(() => (window as unknown as { __shown: unknown[] }).__shown)).toEqual([
    { title: "widgets#11 gate (c1)", body: "Merge #81 at d4db97c?\nChecks are green.", tag: "inspan-c1" },
  ]);
});
