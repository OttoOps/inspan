const EDGE = 28;
const LOCK = 12;
const FLICK_MS = 100;
export const FLICK_PX_PER_MS = .65;

export function insideScreen(x: number): boolean {
  return x >= EDGE && x <= innerWidth - EDGE && (window.visualViewport?.scale ?? 1) === 1;
}

export class Swipe {
  dx = 0;
  private peak = 0;
  private samples: { dx: number; time: number }[];

  constructor(private x: number, private y: number, time: number) {
    this.samples = [{ dx: 0, time }];
  }

  move(x: number, y: number, time: number): "wait" | "cancel" | "drag" {
    const dx = x - this.x;
    const dy = y - this.y;
    if (!this.peak) {
      if (Math.max(Math.abs(dx), Math.abs(dy)) < LOCK) return "wait";
      if (Math.abs(dx) < 1.5 * Math.abs(dy)) return "cancel";
    }
    this.dx = dx;
    this.peak = Math.max(this.peak, Math.abs(dx));
    this.samples = this.samples.filter(s => time - s.time <= FLICK_MS);
    this.samples.push({ dx, time });
    return "drag";
  }

  commit(distance: number, time: number): boolean {
    if (Math.abs(this.dx) >= distance) return true;
    const recent = this.samples.find(s => time - s.time <= FLICK_MS);
    if (!recent || Math.abs(this.dx) < 40 || this.peak >= distance || this.peak - Math.abs(this.dx) > 4) return false;
    const travel = Math.sign(this.dx) * (this.dx - recent.dx);
    return travel >= 24 && travel >= FLICK_PX_PER_MS * (time - recent.time);
  }
}
