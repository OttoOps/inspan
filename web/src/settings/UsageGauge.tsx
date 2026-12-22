import type { HealthKind } from "./readiness";

const WIDTH = 48;

export function UsageGauge({ usageLeft, reserve, kind }: { usageLeft: number; reserve: number | null; kind: HealthKind }) {
  const left = Math.max(0, Math.min(100, usageLeft));
  const fill = Math.max(left > 0 ? 2 : 0, Math.round((left / 100) * WIDTH));
  const tick = reserve != null && reserve > 0 && reserve < 100 ? Math.min(WIDTH - 2, Math.round((reserve / 100) * WIDTH)) : null;
  return (
    <svg className="md-meter" data-kind={kind} viewBox={`0 0 ${WIDTH} 8`} aria-hidden="true" focusable="false">
      <rect x="0" y="2" width={WIDTH} height="4" rx="2" className="md-meter-track" />
      {fill > 0 && <rect x="0" y="2" width={fill} height="4" rx="2" className="md-meter-fill" />}
      {tick !== null && <rect x={tick} y="0" width="2" height="8" rx="0.5" className="md-meter-res" />}
    </svg>
  );
}
