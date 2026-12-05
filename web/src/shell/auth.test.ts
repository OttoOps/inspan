import { describe, expect, it } from "vitest";
import { authView, pairLink } from "./auth";

describe("authView", () => {
  it("asks a new browser to pair and sends /v2 back to /v2 after pairing", () => {
    const v = authView(401, { error: "pairing session required", auth: { kind: "pairing", reason: "missing", pairingUrl: "/pair" } }, false, "/v2/");
    expect(v.title).toBe("Sign in to the Inspan board");
    expect(v.desc).toBe("This browser needs a remote pairing session to open the board.");
    expect(v.cmd).toBe("inspan board pair");
    expect(v.hint).toBe("Run on the host, then choose Open pairing page and paste the link it prints there, to come back to this board:");
    expect(v.pairHref).toBe("/pair?next=%2Fv2%2F");
    expect(authView(401, null, false, "/").hint).toBe("Run on the host, then scan the QR code or open the pairing link:");
    expect(v.detail).toBe("pairing session required");
  });

  it("calls a refused session expired once the board had connected", () => {
    expect(authView(401, null, true, "/v2/").title).toBe("Session expired or revoked");
    expect(authView(401, { auth: { kind: "pairing", reason: "expired" } }, false, "/v2/").title).toBe("Session expired or revoked");
  });

  it("names the denied Tailscale login and offers no pairing", () => {
    const v = authView(403, { error: "Tailscale user is not allowed to access this board", auth: { kind: "tailscale_denied", login: "eve@example.com" } }, false, "/v2/");
    expect(v.title).toBe("Access denied");
    expect(v.login).toBe("eve@example.com");
    expect(v.desc).toBe("Signed in via Tailscale as eve@example.com, which is not allowed to access this board.");
    expect(v.pairHref).toBeNull();
    expect(v.cmd).toBe("");
  });

  it.each([
    ["tailscale_unavailable", "Tailscale sign-in required", "inspan doctor"],
    ["tailscale_missing", "Tailscale sign-in required", "inspan doctor"],
    ["remote_disabled", "Remote access is off", "inspan board expose --tailscale"],
  ])("explains %s", (kind, title, cmd) => {
    const v = authView(403, { auth: { kind } }, false, "/v2/");
    expect(v.title).toBe(title);
    expect(v.cmd).toBe(cmd);
    expect(v.pairHref).toBeNull();
  });

  it("falls back to the server's message for any other refusal", () => {
    const v = authView(403, { error: "origin mismatch" }, false, "/v2/");
    expect(v.title).toBe("Access denied");
    expect(v.desc).toBe("origin mismatch");
    expect(v.detail).toBe("");
  });
});

describe("pairLink", () => {
  it("keeps the classic board's link and refuses an off-site pairing URL", () => {
    expect(pairLink("/pair", "/")).toBe("/pair");
    expect(pairLink("https://evil.example/pair", "/v2/")).toBe("/pair?next=%2Fv2%2F");
    expect(pairLink("//evil.example/pair", "/")).toBe("/pair");
  });
});
