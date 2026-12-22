import type { AgeShape, LaunchRoom, SeverityInfo } from "./triageJudge";

export function SeverityBars({ info }: { info: SeverityInfo }) {
  const bars = info.tier;
  return (
    <span className="ni-sev" data-tier={bars} data-kind={info.kind} title={info.reason}>
      <svg className="ni-sev-svg" viewBox="0 0 14 14" aria-hidden="true" focusable="false">
        <rect x="1" y="9" width="3" height="4" rx="1" className={bars >= 1 ? "ni-sev-on" : "ni-sev-tick"} />
        <rect x="5.5" y="5.5" width="3" height="7.5" rx="1" className={bars >= 2 ? "ni-sev-on" : "ni-sev-off"} />
        <rect x="10" y="2" width="3" height="11" rx="1" className={bars >= 3 ? "ni-sev-on" : "ni-sev-off"} />
      </svg>
      <span className="sr">{info.reason}</span>
    </span>
  );
}

export function AgeBar({ shape }: { shape: AgeShape }) {
  return (
    <span className="ni-agebar" data-band={shape.band} data-step={shape.step} aria-hidden="true">
      <span className="ni-agebar-fill" />
    </span>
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

export function RoomMeter({ room, compact = false }: { room: LaunchRoom; compact?: boolean }) {
  const usedW = room.ticketCap > 0 ? Math.max(0, Math.min(100, Math.round((room.ticketUsed / room.ticketCap) * 100))) : 0;
  return (
    <span className={`ni-room${compact ? " ni-room-sm" : ""}`} data-tone={room.tone} title={room.detail}>
      <svg className="ni-room-svg" viewBox="0 0 44 6" aria-hidden="true" focusable="false">
        <rect x="0" y="0" width="44" height="6" rx="3" className="ni-room-track" />
        <rect x="0" y="0" width={Math.round((44 * usedW) / 100)} height="6" rx="3" className="ni-room-used" />
      </svg>
      <span className="ni-room-t num">
        {compact ? (
          room.tone === "full" ? (
            room.ticketFree === 0 ? "Cap full" : "Exec full"
          ) : (
            `${room.ticketFree} slots free`
          )
        ) : (
          room.short
        )}
      </span>
    </span>
  );
}
