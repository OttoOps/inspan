import { describe, expect, it } from "vitest";
import { MAX_QUERY, nearMatch, prefixDistance } from "./near";

const ext = (namespace: string, name: string, displayName: string, description: string) => ({ namespace, name, displayName, description });
const chars = (s: string) => [...s];

describe("nearMatch", () => {
  const catppuccin = ext("catppuccin", "catppuccin-vsc", "Catppuccin for VSCode", "Soothing pastel theme");
  const night = ext("acme", "night-owl", "Night Owl", "A theme for night owls");

  it("keeps an extension for each keystroke of a partial or misspelled name", () => {
    for (const q of ["cat", "catp", "catpu", "catpucc", "catpucci", "catppucin", "Catppuccin Moca"]) {
      expect(nearMatch(q, catppuccin), q).toBe(true);
      expect(nearMatch(q, night), q).toBe(false);
    }
    expect(nearMatch("nightowl", night)).toBe(true);
    expect(nearMatch("night ow", night)).toBe(true);
    expect(nearMatch("night ow", ext("acme", "nightly", "Nightly", ""))).toBe(false);
  });

  it("counts combining marks as letters, as the service does", () => {
    expect(nearMatch("दीपख", ext("acme", "deepak", "दीपक", ""))).toBe(true);
  });

  it("matches nothing for a query longer than the service takes", () => {
    expect(nearMatch("night ".repeat(MAX_QUERY / 5), night)).toBe(false);
    expect(nearMatch("c".repeat(5000), catppuccin)).toBe(false);
    expect(nearMatch("🎨".repeat(MAX_QUERY) + "catp", catppuccin)).toBe(false);
    expect(nearMatch("🎨".repeat(MAX_QUERY - 5) + " catp", catppuccin)).toBe(true);
  });

  it("drops every extension for noise and an empty query", () => {
    for (const q of ["zzzzqqqq", "---", "dracula", "", "  "]) {
      expect(nearMatch(q, catppuccin), q).toBe(false);
      expect(nearMatch(q, night), q).toBe(false);
    }
  });
});

describe("prefixDistance", () => {
  it("counts edits against the best prefix", () => {
    expect(prefixDistance(chars("catpucc"), chars("catppuccin"))).toBe(1);
    expect(prefixDistance(chars("mocah"), chars("mocha"))).toBe(1);
    expect(prefixDistance(chars("cat"), chars("catppuccin"))).toBe(0);
    expect(prefixDistance(chars("abc"), chars(""))).toBe(3);
  });
});
