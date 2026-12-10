import { describe, expect, it } from "vitest";
import { usageStats } from "../test/fixtures";
import { bucketWidth, countLine, RP_PICK, runningLine, tok, usageView } from "./usage";

const labels = { "claude-a": "Claude A", "claude-b": "Claude B" };

function pool() {
  return usageStats({
    mode: "pool",
    pool: "claude",
    strategy: "weighted",
    picks: 4,
    window: "24h",
    members: [
      { instanceId: "claude-a", status: "limited", share: 0.25, picks: 1, reason: "limited until 21:00", limitedUntilLocal: "21:00 UTC", limitReason: "5h window", reasons: { weighted: 1 }, skips: { limited: 2 } },
      { instanceId: "claude-b", status: "ready", share: 0.75, picks: 3, reason: "", usageLeft: 41.6, reasons: { weighted: 2, headroom: 1 }, skips: {} },
    ],
    former: [{ instanceId: "old-c", picks: 2 }],
    reasons: { weighted: 3, headroom: 1 },
    series: { bucketMinutes: 90, buckets: [{ counts: { "claude-a": 1 } }, { counts: { "claude-b": 2 } }, { counts: { "claude-b": 1, "old-c": 2 } }] },
    tokens: { input: 1200, output: 3400, runs: 2, byInstance: { "claude-b": { input: 1200, output: 3400, runs: 2 } }, byProvider: { claudeAgent: { input: 1200, output: 3400, runs: 2 } } },
    tokenSeries: { bucketMinutes: 30, buckets: [{ input: { "claude-b": 200 }, output: { "claude-b": 400 } }, { input: { "claude-b": 1000 }, output: { "claude-b": 3000 } }] },
    recent: [{ at: "", atLocal: "10:05 UTC", instanceId: "claude-b", kind: "headroom" }],
  });
}

describe("launch routing usage", () => {
  it("sorts members by share and names them by instance label", () => {
    const v = usageView(pool(), [{ instanceId: "claude-b", threads: 2 }], labels);
    expect(v.members.map((m) => m.name)).toEqual(["Claude B", "Claude A"]);
    expect(v.members[0]!.facts).toBe("ready · 3 picks · 2 running · 42% usage left");
    expect(v.members[0]!.why).toBe("picked by weight 2 · headroom 1");
    expect(v.members[1]!.facts).toBe("limited · 1 pick · 0 running");
    expect(v.members[1]!.limitedUntil).toBe("21:00");
    expect(v.members[1]!.why).toBe("picked by weight 1. skipped: limited 2");
    expect(v.totals).toBe("4 picks in the last 24h · 2 by former members · 2 running");
  });

  it("tells a member held for want of a usage reading from one at its reserve", () => {
    const d = pool();
    d.members = [
      { instanceId: "claude-a", status: "unread", share: 0, picks: 0, reserve: 20, usageLeft: null, reason: "no usage reading, so its 20% reserve keeps it for last-resort picks", reasons: {}, skips: { unread: 3 } },
      { instanceId: "claude-b", status: "reserve", share: 1, picks: 3, reserve: 20, usageLeft: 12, reason: "held at its 20% reserve with 12% left", reasons: { weighted: 3 }, skips: { reserve: 1 } },
    ];
    const [b, a] = usageView(d, null, labels).members;
    expect(a!.facts).toBe("usage unknown, held · 0 picks");
    expect(a!.why).toBe("no usage reading, so its 20% reserve keeps it for last-resort picks. skipped: usage unknown 3");
    expect(a!.reserve).toBe(20);
    expect(b!.facts).toBe("at reserve · 3 picks · 12% usage left");
    expect(b!.why).toBe("held at its 20% reserve with 12% left. picked by weight 3. skipped: at reserve 1");
  });

  it("leaves out member running counts when live routing is unknown", () => {
    const v = usageView(pool(), null, labels);
    expect(v.members[1]!.facts).toBe("limited · 1 pick");
  });

  it("draws stacked pick bars scaled to the busiest bar", () => {
    const v = usageView(pool(), null, labels);
    expect(v.picks!.label).toBe("4 picks in the last 24h in 3 bars of 1.5 h, at most 3 in one bar");
    expect(v.picks!.bars.map((b) => b.segs.map((s) => [s.id, Math.round(s.pct)]))).toEqual([[["claude-a", 33]], [["claude-b", 67]], [["claude-b", 33], ["old-c", 67]]]);
    expect(v.picks!.bars[2]!.title).toBe("3 picks");
    expect(v.picks!.key.map((k) => [k.name, k.color])).toEqual([["Claude A", 0], ["Claude B", 1], ["old-c", 2]]);
    expect(v.why).toBe("Picks: weight 3 · headroom 1. Skips: limited 2.");
    expect(v.recent).toEqual([{ at: "10:05", title: null, text: "Claude B · headroom" }]);
  });

  it("totals tokens by provider and instance", () => {
    const v = usageView(pool(), null, labels);
    expect(v.tokensLine).toBe("1.2k in · 3.4k out · 2 runs in the last 24h");
    expect(v.providers).toBe("By provider: claudeAgent 1.2k in · 3.4k out");
    expect(v.tokens!.key).toEqual([{ id: "claude-b", name: "Claude B", color: 1, extra: "4.6k" }]);
    expect(v.tokens!.label).toBe("4.6k tokens in the last 24h in 2 bars of 30 min, at most 4k in one bar");
  });

  it("says when T3 reports no tokens", () => {
    expect(usageView(usageStats({ tokens: null }), null, null).tokensLine).toBe("T3 reports no token counts yet.");
    expect(usageView(usageStats({ window: "all", tokens: { input: 0, output: 0, runs: 0 } }), null, null).tokensLine).toBe("No token counts in all kept runs.");
  });

  it("describes a launch with no pool", () => {
    const v = usageView(usageStats({ mode: "single", members: [{ instanceId: "codex", status: "ready", model: "gpt", effort: "high" }] }), null, null);
    expect(v.pool).toBe(false);
    expect(v.totals).toBe("no pool: every launch runs on one instance");
    expect(v.members[0]!.facts).toBe("ready · gpt · effort high");
    expect(v.picks).toBeNull();
  });

  it("formats counts, token sizes and bar widths", () => {
    expect(countLine({ moved: 1, weighted: 3, priority: 3, x: 0 }, RP_PICK)).toBe("priority 3 · weight 3 · moved 1");
    expect([tok(999), tok(1500), tok(123456), tok(2_500_000), tok(7e12)]).toEqual(["999", "1.5k", "123k", "2.5M", "7000B"]);
    expect([bucketWidth(45), bucketWidth(60), bucketWidth(150)]).toEqual(["45 min", "1 h", "2.5 h"]);
  });

  it("reads running threads", () => {
    expect(runningLine(null, "T3 down", null)).toBe("Running threads unknown: T3 down");
    expect(runningLine(null, null, null)).toBe("Running threads unknown.");
    expect(runningLine([{ instanceId: "claude-a", threads: 0 }], null, labels)).toBe("No threads running.");
    expect(runningLine([{ instanceId: "claude-a", threads: 2 }], null, labels)).toBe("Claude A 2");
  });
});
