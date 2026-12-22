import type { GroupMarkCounts, LaunchRoom, SeverityInfo, SeverityTier } from "./triageJudge";

export function MarkShape({ tier, small = false }: { tier: SeverityTier; small?: boolean }) {
  return (
    <svg className={small ? "ni-sev-svg ni-sev-sm" : "ni-sev-svg"} viewBox="0 0 14 14" aria-hidden="true" focusable="false">
      {tier === 3 ? (
        <path d="M7 1.8 13 12.2H1L7 1.8Z" className="ni-sev-solid" />
      ) : tier === 2 ? (
        <path d="M7 2.2 12.4 11.8H1.6L7 2.2Z" className="ni-sev-line" />
      ) : tier === 1 ? (
        <>
          <circle cx="7" cy="7" r="5" className="ni-sev-line" />
          <path d="M7 4.7v4.6M4.9 6.6 7 4.5l2.1 2.1" className="ni-sev-line" />
        </>
      ) : (
        <circle cx="7" cy="7" r="2.4" className="ni-sev-muted" />
      )}
    </svg>
  );
}

export function ReportGlyph({ info, decorative = false }: { info: SeverityInfo; decorative?: boolean }) {
  return (
    <span className="ni-sev" data-tier={info.tier} data-kind={info.kind} title={decorative ? undefined : info.plainReason}>
      <MarkShape tier={info.tier} />
      {decorative ? null : <span className="sr">{info.plainReason}</span>}
    </span>
  );
}

export function SeverityBars({ info }: { info: SeverityInfo }) {
  return <ReportGlyph info={info} />;
}

export function GroupMarkTally({ counts }: { counts: GroupMarkCounts }) {
  const parts: Array<{ tier: SeverityTier; n: number; word: string }> = [];
  if (counts.risky) parts.push({ tier: 3, n: counts.risky, word: "risky" });
  if (counts.broken) parts.push({ tier: 2, n: counts.broken, word: "broken" });
  if (counts.improvement) parts.push({ tier: 1, n: counts.improvement, word: "improvement" });
  if (counts.upkeep) parts.push({ tier: 0, n: counts.upkeep, word: "upkeep" });
  if (!parts.length) return null;
  return (
    <span className="ni-hd-marks" aria-hidden="true">
      <span className="ni-hd-sep">·</span>
      {parts.map((p) => (
        <span key={p.tier} className="ni-hd-m" data-tier={p.tier} title={`${p.n} ${p.word}`}>
          <MarkShape tier={p.tier} small />
          <span className="num">{p.n}</span>
        </span>
      ))}
    </span>
  );
}

export function MarkKey() {
  return (
    <div className="ni-key" aria-label="Report mark key">
      <span className="ni-key-item" data-tier="3">
        <MarkShape tier={3} small />
        <span>Risky broken (guess)</span>
      </span>
      <span className="ni-key-item" data-tier="2">
        <MarkShape tier={2} small />
        <span>Broken</span>
      </span>
      <span className="ni-key-item" data-tier="1">
        <MarkShape tier={1} small />
        <span>Improvement</span>
      </span>
      <span className="ni-key-item" data-tier="0">
        <MarkShape tier={0} small />
        <span>Upkeep</span>
      </span>
    </div>
  );
}

export function SimilarGlyph() {
  return (
    <svg className="ni-sim-ico" viewBox="0 0 14 14" aria-hidden="true" focusable="false">
      <rect x="2" y="2" width="7" height="7" rx="1.5" fill="none" stroke="currentColor" strokeWidth="1.4" />
      <path d="M5.5 11.5h5a1.5 1.5 0 0 0 1.5-1.5V5" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" />
    </svg>
  );
}

export function SlotCells({ room, compact = false }: { room: LaunchRoom; compact?: boolean }) {
  const cap = Math.max(1, room.ticketCap);
  const cells = Math.min(cap, 30);
  const usedCells = cap <= 30 ? Math.min(cells, room.ticketUsed) : Math.round((room.ticketUsed / cap) * cells);
  const nextIdx = room.tone !== "full" && usedCells < cells ? usedCells : -1;
  const fullTicket = room.ticketFree === 0;
  const step = 100 / cells;
  const gap = cells > 20 ? 0.8 : 1.2;
  const w = Math.max(1.2, step - gap);

  return (
    <div className={`ni-room-box${compact ? " ni-room-compact" : ""}`} data-tone={room.tone} title={room.detail}>
      <div className="ni-room-head">
        <span className="ni-room-dot" aria-hidden="true" />
        <span className="ni-room-verdict">{room.verdict}</span>
        <span className="ni-room-counts num">{compact && room.tone !== "full" ? room.short.split(" · ")[0] : room.short}</span>
      </div>
      <svg className="ni-cells-svg" viewBox="0 0 100 6" preserveAspectRatio="none" aria-hidden="true" focusable="false">
        {Array.from({ length: cells }, (_, idx) => {
          const cls =
            idx === nextIdx
              ? "ni-cell-next"
              : idx < usedCells
                ? fullTicket
                  ? "ni-cell-full"
                  : "ni-cell-used"
                : "ni-cell-free";
          return <rect key={idx} x={Number((idx * step).toFixed(2))} y="0" width={Number(w.toFixed(2))} height="6" rx="1" className={cls} />;
        })}
      </svg>
    </div>
  );
}

export function RoomMeter({ room, compact }: { room: LaunchRoom; compact?: boolean }) {
  return <SlotCells room={room} compact={compact} />;
}
