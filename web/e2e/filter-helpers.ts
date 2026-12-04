import type { Page, Route } from "@playwright/test";
import { boardState, serveLayouts } from "./board";

export interface SavedContext {
  id: string;
  name: string;
  spec: { projects?: string[]; statuses?: string[]; kinds?: string[]; q?: string | null };
  createdAt: string;
  updatedAt: string;
}

export class FakeContexts {
  readonly list = new Map<string, SavedContext>();
  readonly calls: { method: string; id: string; body: Record<string, unknown> | null }[] = [];
  rev = 1;

  async handle(route: Route): Promise<void> {
    const req = route.request();
    const id = decodeURIComponent(new URL(req.url()).pathname.split("/").pop() ?? "");
    const method = req.method();
    const body = method === "PUT" ? (req.postDataJSON() as Record<string, unknown>) : null;
    this.calls.push({ method, id, body });
    if (method === "DELETE") {
      if (!this.list.delete(id)) return route.fulfill({ status: 404, json: { error: `No context ${id}.` } });
      return route.fulfill({ status: 200, json: { deleted: id, rev: ++this.rev } });
    }
    if (method !== "PUT" || !body) return route.fulfill({ status: 405, json: { error: "method" } });
    const was = this.list.get(id);
    const name = typeof body.name === "string" ? body.name.trim() : was?.name;
    if (!name) return route.fulfill({ status: 400, json: { error: "Name the context." } });
    if (name.length > 60) return route.fulfill({ status: 400, json: { error: "A context name is at most 60 characters." } });
    if (name.toLowerCase() === "all") return route.fulfill({ status: 400, json: { error: "A context cannot be named All." } });
    if ([...this.list.values()].some((c) => c.id !== id && c.name.toLowerCase() === name.toLowerCase())) {
      return route.fulfill({ status: 409, json: { error: `A context named ${name} already exists.` } });
    }
    const at = "2026-12-03T10:00:00Z";
    const c: SavedContext = { id, name, spec: (body.spec as SavedContext["spec"]) ?? was?.spec ?? {}, createdAt: was?.createdAt ?? at, updatedAt: at };
    this.list.set(id, c);
    return route.fulfill({ status: was ? 200 : 201, json: { context: c, rev: ++this.rev } });
  }

  state<T extends object>(base: T): T & { rev: number; contexts: SavedContext[] } {
    return { ...base, rev: this.rev, contexts: [...this.list.values()] };
  }
}

export async function serveFiltered(page: Page, base: object, contexts = new FakeContexts()): Promise<FakeContexts> {
  const now = () => contexts.state(base);
  await page.route("**/api/events", (route) =>
    route.fulfill({ status: 200, contentType: "text/event-stream", body: `event: state\ndata: ${JSON.stringify(now())}\n\n` }),
  );
  await page.route(/\/api\/state/, (route) => route.fulfill({ status: 200, json: now() }));
  await page.route(/\/api\/(flow|usage-stats)/, (route) => route.fulfill({ status: 200, json: {} }));
  await page.route(/\/api\/contexts\//, (route) => contexts.handle(route));
  await serveLayouts(page);
  return contexts;
}

const ago = (m: number) => new Date(Date.now() - m * 60000).toISOString();

export function ticket(repo: string, n: number, extra: Record<string, unknown> = {}) {
  return {
    thread: `th-${repo}-${n}`,
    label: `${repo}#${n}`,
    issue: `acme/${repo}#${n}`,
    repo: `acme/${repo}`,
    title: `${repo} ticket ${n}`,
    status: "idle",
    done: false,
    workers: [],
    upAt: ago(12),
    lastProgressAt: ago(12),
    activeSlots: 1,
    ...extra,
  };
}

export function filterBoard() {
  const tree = [
    ticket("widgets", 12, {
      status: "running",
      workers: [
        {
          thread: "w-12",
          label: "widgets#12 PR 1/1",
          status: "running",
          pr: { url: "https://github.com/acme/widgets/pull/83", number: 83, state: "open", verdict: "review" },
          upAt: ago(4),
        },
      ],
    }),
    ticket("widgets", 13, { title: "Style the cards" }),
    ticket("gizmo", 30, { title: "Gizmo crash", pr: { url: "https://github.com/acme/gizmo/pull/90", number: 90, state: "open", verdict: "draft" } }),
  ];
  const card = (id: string, thread: string, kind: string, label: string, text: string) => ({
    repo: thread.includes("gizmo") ? "acme/gizmo" : "acme/widgets",
    project: null,
    id,
    kind,
    label,
    ticket: thread,
    link: null,
    text,
    handle: null,
    options: ["merge", "hold"],
    at: ago(5),
    atLocal: "03:25",
    token: `tok-${id}`,
  });
  const cards = [
    card("c1", "th-widgets-13", "gate", "widgets#13", "Merge https://github.com/acme/widgets/pull/82 at d4db97c?"),
    card("c2", "th-gizmo-30", "blocker", "gizmo#30", "Tests fail on main."),
  ];
  return { ...boardState(cards), tree, counts: { cards: 2, tickets: 3, running: 1, settled: 0, newIssues: 0 }, openTickets: 3 };
}
