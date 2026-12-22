import { useMemo, useState } from "react";
import type { HistoryEvent } from "../api/generated/HistoryEvent";
import { useBoardFilter } from "../filter/FilterProvider";
import { Lead, JumpCounts, type JumpCount } from "../layout/Lead";
import { useRevealPane } from "../layout/nav";
import { TaskTitle } from "../layout/TaskTitle";
import { hmAt } from "../shell/time";
import type { FeedGroup } from "./activity";
import { useAttention } from "./attention";
import { feedTime, isFresh, movedSince, type Since } from "./digest";
import { evidenceOf, leadTicket, ticketName, useMovement, type Links } from "./movement";
import { age } from "./needs";
import { ThreadLink } from "./NeedsYou";
import { titleOf, type Ticket } from "./tickets";

const LISTED = 6;

function sinceText(since: Since, now: number): string {
  if (since.at === null) return "last hour";
  const same = new Date(since.at).toDateString() === new Date(now).toDateString();
  return same ? `since ${hmAt(since.at)}` : "since your last look";
}

function Move({ e, links, tickets }: { e: HistoryEvent; links: Links; tickets: readonly Ticket[] }) {
  const to = evidenceOf(e, links);
  const lead = leadTicket(e);
  const t = lead ? tickets.find((x) => x.thread === lead.thread) : undefined;
  const ref = to?.text.split("/").pop() ?? ticketName(lead);
  const title = e.pr?.title || (t ? titleOf(t) : "");
  return (
    <li>
      {title ? (
        <span className="af-move-t">
          <TaskTitle text={title} />
        </span>
      ) : null}
      {to ? (
        <ThreadLink href={to.href} label={`Open ${to.text}`}>
          {ref}
        </ThreadLink>
      ) : (
        <span>{ref}</span>
      )}
    </li>
  );
}

export function ActivityLead({ groups, since, now, tickets, full }: { groups: readonly FeedGroup[]; since: Since; now: number; tickets: readonly Ticket[]; full: boolean }) {
  const { movement, links } = useMovement();
  const attention = useAttention();
  const filter = useBoardFilter();
  const reveal = useRevealPane();
  const [open, setOpen] = useState<string | null>(null);
  const moves = useMemo(() => movedSince(movement, since), [movement, since]);
  const fresh = groups.filter((g) => isFresh(g, since));
  const work = new Set(fresh.flatMap((g) => g.ticket ? [g.ticket] : []));
  const n = work.size || fresh.length;
  const word = work.size ? (n === 1 ? "ticket" : "tickets") : n === 1 ? "notice" : "notices";
  const period = <span className="af-period"> {sinceText(since, now)}</span>;
  const newest = feedTime(groups[0]?.rows[0]);
  const asked = (attention?.due ?? []).filter((c) => filter.card(c) && Date.parse(c.at) > since.from).length;
  const jumps: JumpCount[] = [];
  if (asked)
    jumps.push({ key: "needs", count: asked, word: asked === 1 ? "new ask" : "new asks", icon: "gate", label: `Go to Needs you, ${asked} new`, tone: "needs", go: () => reveal("needs") });
  const flip = (key: string) => () => setOpen((k) => (k === key ? null : key));
  const listed = (key: "merges" | "starts", said: string, tone: JumpCount["tone"]) => {
    const list = moves?.[key] ?? [];
    if (!moves || !list.length) return;
    jumps.push({ key, count: list.length, icon: key === "merges" ? "prs" : "resume", word: `${said}${moves.span}`, label: `${open === key ? "Hide" : "Show"} ${list.length} ${said}`, tone, open: open === key, go: flip(key) });
  };
  listed("merges", "merged", "done");
  listed("starts", "started", "moving");
  const shown = open === "merges" || open === "starts" ? (moves?.[open] ?? []) : [];
  return (
    <div className="af-lead">
      {n ? (
        <Lead tone="news" focus={full && fresh.length === groups.length ? `${n}+` : n} rest={<> {word} changed{period}</>} />
      ) : since.at === null ? (
        <Lead tone="waiting" focus="Quiet" rest={newest ? ` for ${age(new Date(newest).toISOString(), now).replace(/ \d+m$/, "")}` : ""} />
      ) : (
        <Lead tone="done" focus="Nothing new" rest={period} />
      )}
      {jumps.length ? <JumpCounts rows={jumps} label="What moved" className="af-jumps" /> : null}
      {shown.length ? (
        <ul className="af-moves" aria-label={open === "merges" ? "Merged" : "Started"}>
          {shown.slice(0, LISTED).map((e) => (
            <Move key={e.id} e={e} links={links} tickets={tickets} />
          ))}
          {shown.length > LISTED ? <li className="af-rest">{`and ${shown.length - LISTED} more on Glance`}</li> : null}
        </ul>
      ) : null}
    </div>
  );
}
