import { describe, expect, it } from "vitest";
import { card, exceptionCard } from "../test/fixtures";
import { freshCards, freshNote, notifyHint, notifyOptions, notifyTitle, notifyWord, seenMark, shouldNotify, withSeen } from "./notify";

describe("freshCards", () => {
  it("treats a card as new until its id and time have been seen", () => {
    const a = card({ id: "c1", at: "2026-12-01T10:00:00Z" });
    const b = card({ id: "c2", at: "2026-12-01T10:05:00Z" });
    const seen = withSeen(new Set(), [a]);
    expect(seenMark(a)).toBe("c1@2026-12-01T10:00:00Z");
    expect(freshCards([a, b], seen)).toEqual([b]);
    const again = card({ id: "c1", at: "2026-12-01T11:00:00Z" });
    expect(freshCards([again], withSeen(seen, [b]))).toEqual([again]);
  });

  it("keeps a card seen after it leaves the board", () => {
    const a = card({ id: "c1" });
    const seen = withSeen(withSeen(new Set(), [a]), []);
    expect(freshCards([a], seen)).toEqual([]);
  });

  it("does not change the set it is given", () => {
    const seen = new Set<string>();
    withSeen(seen, [card()]);
    expect(seen.size).toBe(0);
  });
});

describe("freshNote", () => {
  it("counts new decisions and the blockers among them", () => {
    expect(freshNote([card()])).toBe("1 new decision");
    expect(freshNote([card(), card({ kind: "report" })])).toBe("2 new decisions");
    expect(freshNote([card({ kind: "blocker" }), card()])).toBe("2 new decisions, 1 blocker");
    expect(freshNote([card({ kind: "error" }), card({ kind: "escalate" }), card()])).toBe("3 new decisions, 2 blockers");
  });
});

describe("notification text", () => {
  it("titles the card by label, kind and id and sends its plain text", () => {
    expect(notifyTitle(card({ id: "c7", kind: "gate", label: "widgets#12" }))).toBe("widgets#12 gate (c7)");
    expect(notifyTitle(card({ id: "c7", kind: "blocker", label: null }))).toBe("blocker (c7)");
    expect(notifyOptions(card({ id: "c7", text: "**ACTION NEEDED:** Merge `#81`?" }))).toEqual({ body: "Merge #81?", tag: "inspan-c7", icon: "/icon-192.png" });
  });

  it("keeps a one-time exception's URLs in view", () => {
    const item = exceptionCard("t1", { id: "c8", text: "Allow once? Deploy · [production](https://acme.example/prod)" });
    expect(notifyOptions(item).body).toBe("Allow once? Deploy · production (https://acme.example/prod)");
  });

  it("words the button for each permission", () => {
    expect(notifyWord("default", false)).toBe("Notify me");
    expect(notifyWord("granted", false)).toBe("Notifications on");
    expect(notifyWord("denied", false)).toBe("Notifications blocked");
    expect(notifyWord("granted", true)).toBe("Notifications unavailable");
    expect(notifyHint("default", false)).toBe("Show a browser notification for each new decision while this tab is hidden");
    expect(notifyHint("granted", false)).toBeUndefined();
    expect(notifyHint("denied", false)).toBeUndefined();
    expect(notifyHint("default", true)).toBe("This browser does not support direct page notifications");
  });

  it("notifies only from a hidden tab with permission granted", () => {
    expect(shouldNotify(true, "granted", false)).toBe(true);
    expect(shouldNotify(false, "granted", false)).toBe(false);
    expect(shouldNotify(true, "default", false)).toBe(false);
    expect(shouldNotify(true, "denied", false)).toBe(false);
    expect(shouldNotify(true, null, false)).toBe(false);
    expect(shouldNotify(true, "granted", true)).toBe(false);
  });
});
