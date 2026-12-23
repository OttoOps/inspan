import { describe, expect, it } from "vitest";
import { prAtRef, prAtUrl, samePr } from "./samePr";

const hub = prAtUrl("https://github.com/acme/widgets/pull/99")!;
const lab = prAtUrl("https://gitlab.acme.example/acme/widgets/-/merge_requests/99")!;

describe("same pull request", () => {
  it("never mixes two forges that share a path and a number", () => {
    expect(samePr(hub, lab)).toBe(false);
    expect(samePr(prAtRef("acme/widgets!99"), hub)).toBe(false);
    expect(samePr(prAtRef("gitlab.other.example/acme/widgets!99"), lab)).toBe(false);
    expect(samePr(prAtRef("gitlab.acme.example/acme/widgets#99"), hub)).toBe(false);
  });

  it("reads the short ways to write one", () => {
    for (const ref of ["acme/widgets!99", "widgets!99", "!99", "gitlab.acme.example/acme/widgets#99"]) expect(samePr(prAtRef(ref), lab), ref).toBe(true);
    for (const ref of ["Acme/Widgets#99", "widgets#99", "#99"]) expect(samePr(prAtRef(ref), hub), ref).toBe(true);
    for (const ref of ["other/widgets#99", "acme/widgets#98", "idgets#99", "acme/gizmo#99"]) expect(samePr(prAtRef(ref), hub), ref).toBe(false);
  });

  it("reads a forge whose host has no dot", () => {
    const own = prAtUrl("https://gitlab/acme/widgets/-/merge_requests/99")!;
    expect(samePr(prAtRef("gitlab/acme/widgets#99"), own)).toBe(true);
    expect(samePr(prAtRef("forge/acme/widgets#99"), own)).toBe(false);
    expect(samePr(prAtRef("gitlab/acme/widgets#99"), hub)).toBe(false);
  });

  it("knows no pull request behind another kind of link", () => {
    expect(prAtUrl("https://github.com/acme/widgets/issues/99")).toBeNull();
    expect(prAtUrl(null)).toBeNull();
  });
});
