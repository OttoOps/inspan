import { activityLabel, glanceState, workReason, type GlanceState } from "./glance";
import { dependencyRemainder, requirementLabel, type DependencyBlock, type GlanceRow, type InitRow, type Kept } from "./initiatives";
import { plain, refKey, shortRef, type FlowIndex } from "./needs";
import { minsText } from "./tickets";

const compact = (text: string) => plain(text).replace(/\s+/g, " ").trim();

export function taskTitle(text: string): string {
  const title = compact(text);
  return title.replace(/^(?:build|chore|ci|docs|feat|fix|perf|refactor|style|test)(?:\([^()\n]+\))?:\s+/i, "") || title;
}

export function requestIntent(text: string): string {
  if (text.length > 360 || /\b(no|never|not|without|unless|only|before|after|if|until|instead|except|when|once|while|don't|do|then|must)\b/i.test(text)) return text;
  const alternatives = text.replace(/\.$/, "").split(/,? or /i);
  if (alternatives.length !== 2) return text;
  const image = /^(?:send|share|post|provide|upload|attach) (?:a|an) (?:screenshot|photo|image) (?:showing|of) ((?:your|the) [\w -]+)$/i.exec(alternatives[0]!);
  const reply = /^(send|paste|share|provide|post) (?:this|that) ([\w-]+)( and (?:your|the|a|an) [\w -]+)?$/i.exec(alternatives[1]!);
  if (!image || !reply) return text;
  const subject = image[1]!.split(/ and /i)[0]!;
  if (subject.split(" ").at(-1)?.toLowerCase() !== reply[2]!.toLowerCase()) return text;
  const verb = reply[1]!;
  return verb[0]!.toUpperCase() + verb.slice(1) + " " + subject + (reply[3] ?? "");
}

function projectTopic(name: string): string {
  const title = compact(name).replace(/^Epic:\s+/i, "");
  const topic = /^([^:]{3,32}):\s+\S/.exec(title)?.[1];
  const subject = /^Make ([A-Z][\w-]*(?: [A-Z][\w-]*){0,2}) (?:a|an|the) /.exec(title)?.[1];
  return topic || subject || "";
}

export type ShortNames = Readonly<Record<string, string>>;

export function projectNames(items: readonly { x: Pick<InitRow, "id" | "name"> }[], picked: ShortNames = {}): Map<string, string> {
  const choices = items.map(({ x }) => ({ id: x.id, topic: projectTopic(x.name) || picked[x.name] || compact(x.name).replace(/^Epic:\s+/i, "") || x.name, full: x.name.replace(/^Epic:\s+/i, "") }));
  const seen = new Set<string>();
  const shared = new Set<string>();
  for (const { topic } of choices) {
    const word = topic.toLowerCase();
    if (seen.has(word)) shared.add(word);
    seen.add(word);
  }
  return new Map(choices.map(({ id, topic, full }) => [id, shared.has(topic.toLowerCase()) ? full : topic]));
}

function dependencyTopic(label: string) {
  const text = taskTitle(label);
  if (/\b(?:not|no|never|without|except|unless|only|before|after|if|until|instead)\b|[?!]/i.test(text)) return text;
  const object = /^(?:[\w.-]+:\s+)?(?:build|define|open|carry|schedule|implement|add|create|enable|restore|update|finish|complete|fix)\s+(?:the |an? )?(.+)$/i.exec(text)?.[1];
  if (!object) return text;
  const topic = object.split(/\s+(?:from|on|into|and|while|with|when)\s+/i)[0]!;
  return topic.split(" ").length >= 2 && topic.length <= 52 ? topic : text;
}

export function dependencyReason(dependency: DependencyBlock) {
  const { requirements } = dependency;
  const visible = requirements.slice(0, 2);
  const collision = (names: string[]) => names.length === 2 && names[0]!.toLowerCase() === names[1]!.toLowerCase();
  let labels = visible.map(({ id, title }) => title ? dependencyTopic(title) : shortRef(id));
  if (collision(labels)) labels = visible.map(({ id, title }) => title ? taskTitle(title) : id);
  if (collision(labels)) labels = visible.map(({ id }) => id);
  const suffix = dependencyRemainder(dependency, labels.length);
  const first = labels[0]!;
  const standalone = labels.length === 1 && !suffix && first === requirements[0]!.title && /\b(?:needs?|unavailable|is|are|has|have|failed|blocked|waiting)\b/i.test(first);
  return { prefix: standalone ? "" : "Waiting on ", labels, suffix };
}

export function downstream(items: readonly Kept<GlanceRow>[], fx: FlowIndex, merged: ReadonlySet<string>) {
  const affected = new Set<string>();
  if (!merged.size) return affected;
  for (const { x, gone } of items) {
    if (gone || x.stale) continue;
    const requires = (id: string) => merged.has(refKey(id));
    if (x.dependency?.requirements.some(r => requires(r.id)) ||
      x.readyIds.some(id => fx.nodes.get(id)?.blockedBy?.some(requires))) affected.add(x.id);
  }
  return affected;
}

const tight = (text: string) => text.replace(/(\S+#(\d+)) · #\2 (PR \d+\/\d+)/g, (_, ref: string, _n, pr: string) => (pr === "PR 1/1" ? ref : `${ref} ${pr}`));

export const workBrief = (row: GlanceRow, name?: string) => tight(briefOf(row, name));

function briefOf(row: GlanceRow, name?: string) {
  const state = glanceState(row);
  const title = taskTitle(row.motion);
  const motion = name && title.startsWith(name + ": ") ? title.slice(name.length + 2) : title;
  if (state === "blocked" && row.dependency) {
    const { prefix, labels, suffix } = dependencyReason(row.dependency);
    return [prefix + labels.join(" and ") + suffix, row.stall].filter(Boolean).join(" · ");
  }
  if (state === "blocked" && row.blocker && !row.stall && !row.delay) {
    const ask = row.asks.find(a => a.card.cause && row.blocker === `${a.card.label} · ${a.card.cause}`);
    if (ask?.card.cause) return compact(ask.card.cause);
  }
  if (state === "blocked") return workReason({ ...row, motion: "" });
  if (state === "moving" || (state === "needs" && motion && !row.stall)) {
    const ticket = state === "moving" && row.motionSource === "ticket" && activityLabel(row);
    return [ticket, row.phase?.label, motion || row.launch, row.delay].filter(Boolean).join(" · ");
  }
  if (state === "done") return "";
  if (state === "needs" && row.delay && !row.stall) return row.delay;
  if (state === "stalled" && !row.stall && row.sig?.kind === "silent" && row.sig.mins !== null) {
    return workReason(row).replace(`${row.sig.work} · `, "");
  }
  if (state === "waiting" && row.ready > 0 && !row.delay && !row.sig) {
    return row.launch && row.launch !== `${row.ready} ready` ? row.launch : `${row.ready} ready · not running`;
  }
  if (state === "waiting" && row.idleTask && !row.sig && !row.wait && !row.launch) {
    const task = taskTitle(row.idleTask.title);
    const elapsed = row.idleTask.minutes;
    if (task && task !== name) return `${task} · idle${elapsed !== null ? " " + minsText(elapsed) : ""}`;
  }
  return workReason(row);
}

export function workEvidence(row: GlanceRow) {
  const dependency = row.dependency;
  if (!dependency) return workReason(row);
  const requirements = dependency.requirements.map(requirementLabel);
  return [
    `${dependency.issue.id} needs ${requirements.join(", ")}${dependency.unlisted ? " and more" : ""}`,
    row.stall,
    row.motion && `${activityLabel(row)} · ${row.motion}`,
    row.delay,
  ].filter(Boolean).join(" · ");
}

export interface Headline {
  focus: string;
  rest: string;
  tone?: GlanceState;
}

export function headline(items: readonly Kept<GlanceRow>[], current: boolean, uncertain: boolean, due: number, picked?: ShortNames): Headline {
  const live = items.filter(s => !s.gone);
  const total = live.length;
  const count = (state: GlanceState) => live.filter(s => glanceState(s.x) === state).length;
  const noun = current ? "project" : "group";
  if (uncertain) return { focus: "Last known work", rest: "" };
  if (!total) return due ? { focus: String(due), rest: due === 1 ? " request needs you" : " requests need you", tone: "needs" } : { focus: "No active projects", rest: "" };
  const blocked = count("blocked");
  const stalled = count("stalled");
  const moving = count("moving");
  const needs = count("needs");
  const done = count("done");
  const part = (n: number) => total === 1 || total === n ? String(n) : `${n} of ${total}`;
  const subjects = (n: number) => ` ${noun}${total === 1 ? "" : "s"} ${n === 1 ? "is" : "are"}`;
  if (blocked === 1) {
    const project = live.find(s => glanceState(s.x) === "blocked")!;
    const name = projectNames(items, picked).get(project.key);
    if (name && name.length <= 20 && !project.x.foot) return { focus: name, rest: " has a blocker", tone: "blocked" };
  }
  if (blocked) return { focus: part(blocked), rest: ` ${noun}${total === 1 ? "" : "s"} ${blocked === 1 ? "has" : "have"} blockers`, tone: "blocked" };
  if (stalled) return { focus: part(stalled), rest: `${subjects(stalled)} stalled`, tone: "stalled" };
  if (needs || due) return { focus: String(due || needs), rest: due ? due === 1 ? " request needs you" : " requests need you" : ` ${noun}${needs === 1 ? " needs" : "s need"} you`, tone: "needs" };
  if (done === total) return { focus: total === 1 ? `1 ${noun}` : `All ${total} ${noun}s`, rest: total === 1 ? " is complete" : " are complete", tone: "done" };
  if (moving) return { focus: part(moving), rest: `${subjects(moving)} moving`, tone: "moving" };
  return { focus: String(total - done), rest: ` ${noun}${total - done === 1 ? " is" : "s are"} waiting`, tone: "waiting" };
}
