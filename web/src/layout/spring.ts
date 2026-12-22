export interface Spring {
  ms: number;
  easing: string;
}

const SETTLED = 0.002;
const POINTS = 28;
const PLAIN = "cubic-bezier(0.2, 0.7, 0.18, 1)";

function position(damping: number, stiffness: number): (t: number) => number {
  const w = Math.sqrt(stiffness);
  if (damping >= 1) return (t) => 1 - Math.exp(-w * t) * (1 + w * t);
  const wd = w * Math.sqrt(1 - damping * damping);
  return (t) => 1 - Math.exp(-damping * w * t) * (Math.cos(wd * t) + ((damping * w) / wd) * Math.sin(wd * t));
}

export function spring(damping: number, stiffness: number): Spring {
  const at = position(damping, stiffness);
  let end = 2;
  while (end > 0.01 && Math.abs(at(end - 0.001) - 1) < SETTLED) end -= 0.001;
  const stops = Array.from({ length: POINTS + 1 }, (_, i) => (i === POINTS ? 1 : Number(at((end * i) / POINTS).toFixed(3))));
  return { ms: Math.round(end * 1000), easing: `linear(${stops.join(", ")})` };
}

// Damping and stiffness come from ExpressiveMotionTokens.kt in androidx.compose.material3.
export const SPRINGS = {
  fast: spring(0.6, 800),
  move: spring(0.8, 380),
  slow: spring(0.8, 200),
  tint: spring(1, 1600),
} as const;

export type SpringName = keyof typeof SPRINGS;

const drawn = () => typeof CSS !== "undefined" && typeof CSS.supports === "function" && CSS.supports("transition-timing-function", "linear(0, 1)");

export function timing(name: SpringName): { duration: number; easing: string } {
  const { ms, easing } = SPRINGS[name];
  return { duration: ms, easing: drawn() ? easing : PLAIN };
}

export function still(): boolean {
  return typeof window.matchMedia !== "function" || window.matchMedia("(prefers-reduced-motion: reduce)").matches;
}
