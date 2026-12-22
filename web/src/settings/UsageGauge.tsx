import type { HealthKind } from "./readiness";

const WIDTH = 44;

export function UsageGauge({ usageLeft, reserve, kind }: { usageLeft: number; reserve: number | null; kind: HealthKind }) {
  const left = Math.max(0, Math.min(100, usageLeft));
  const fill = Math.max(left > 0 ? 2 : 0, Math.round((left / 100) * WIDTH));
  const tick = reserve != null && reserve > 0 && reserve < 100 ? Math.round((reserve / 100) * WIDTH) : null;
  return (
    <svg className="md-meter" data-kind={kind} viewBox={`0 0 ${WIDTH} 6`} aria-hidden="true" focusable="false">
      <rect x="0" y="1" width={WIDTH} height="4" rx="2" className="md-meter-track" />
      {fill > 0 && <rect x="0" y="1" width={fill} height="4" rx="2" className="md-meter-fill" />}
      {tick !== null && <rect x={tick} y="0" width="1.5" height="6" rx="0.5" className="md-meter-res" />}
    </svg>
  );
}
