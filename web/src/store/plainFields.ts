import { plain } from "../panes/markdown";

const PLAIN: ReadonlySet<string> = new Set([
  "capabilitiesError",
  "cause",
  "detail",
  "error",
  "excerpt",
  "fallback",
  "ghProblem",
  "humanTitle",
  "issueTitle",
  "lastError",
  "launchProblem",
  "message",
  "nextStep",
  "problem",
  "projectsError",
  "readyWhen",
  "reason",
  "refreshError",
  "runningError",
  "summary",
  "threadTitle",
  "ticketLabel",
  "ticketTitle",
  "title",
  "unread",
  "warning",
  "why",
]);
const VERBATIM: ReadonlySet<string> = new Set(["exception", "loosePr", "plan", "project", "projects"]);

interface Labeled {
  label?: string | null;
  rawLabel?: string;
}

export const rawLabel = <T extends string | null | undefined>(of: { label?: T }): T => ((of as Labeled).rawLabel ?? of.label) as T;

export function plainFields<T>(data: T): T {
  if (Array.isArray(data)) data.forEach(plainFields);
  else if (data !== null && typeof data === "object") {
    const fields = data as Record<string, unknown>;
    for (const [key, value] of Object.entries(fields)) {
      if (typeof value === "string") {
        if (key === "label") {
          const said = plain(value) || value;
          if (said !== value) Object.assign(fields, { label: said, rawLabel: value });
        } else if (PLAIN.has(key) || (key === "name" && "health" in fields)) fields[key] = plain(value);
      } else if (!VERBATIM.has(key)) plainFields(value);
    }
  }
  return data;
}
