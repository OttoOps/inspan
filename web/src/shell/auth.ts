export const V2_HOME = "/v2/";

export interface AuthView {
  title: string;
  desc: string;
  login: string | null;
  hint: string;
  cmd: string;
  detail: string;
  pairHref: string | null;
}

type Obj = Record<string, unknown>;

function obj(v: unknown): Obj | null {
  return v !== null && typeof v === "object" && !Array.isArray(v) ? (v as Obj) : null;
}

const str = (v: unknown): string => (typeof v === "string" ? v : "");

export function pairLink(pairingUrl: string, path: string): string {
  const base = pairingUrl.startsWith("/") && !pairingUrl.startsWith("//") ? pairingUrl : "/pair";
  if (!path.startsWith("/v2")) return base;
  return `${base}${base.includes("?") ? "&" : "?"}next=${encodeURIComponent(V2_HOME)}`;
}

export function authView(status: number, data: unknown, everConnected: boolean, path: string): AuthView {
  const d = obj(data);
  const auth = obj(d?.auth);
  const kind = str(auth?.kind) || (status === 403 ? "forbidden" : "pairing");
  const error = str(d?.error);
  let view: Omit<AuthView, "detail">;
  if (kind === "pairing") {
    const expired = auth?.reason === "expired" || everConnected;
    view = {
      title: expired ? "Session expired or revoked" : "Sign in to the Inspan board",
      desc: expired
        ? "This browser's remote session is no longer valid. Pair this device again to continue."
        : "This browser needs a remote pairing session to open the board.",
      login: null,
      hint: path.startsWith("/v2")
        ? "Run on the host, then choose Open pairing page and paste the link it prints there, to come back to this board:"
        : "Run on the host, then scan the QR code or open the pairing link:",
      cmd: "inspan board pair",
      pairHref: pairLink(str(auth?.pairingUrl), path),
    };
  } else if (kind === "tailscale_denied") {
    const login = str(auth?.login);
    view = {
      title: "Access denied",
      desc: login
        ? `Signed in via Tailscale as ${login}, which is not allowed to access this board.`
        : "Your Tailscale account is not allowed to access this board.",
      login: login || null,
      hint: "Switch Tailscale accounts on this device, or set board.remote.allowUsers in Inspan's config.json on the host (include the host's own Tailscale login too, since a non-empty list replaces the default) and restart Inspan.",
      cmd: "",
      pairHref: null,
    };
  } else if (kind === "tailscale_unavailable") {
    view = {
      title: "Tailscale sign-in required",
      desc: "The host could not verify its Tailscale login to authorize this request.",
      login: null,
      hint: "Check Tailscale status and remote board health on the host:",
      cmd: "inspan doctor",
      pairHref: null,
    };
  } else if (kind === "tailscale_missing") {
    view = {
      title: "Tailscale sign-in required",
      desc: "This request did not carry a Tailscale user identity header.",
      login: null,
      hint: "Open the board through its Tailscale Serve HTTPS URL, or check the host:",
      cmd: "inspan doctor",
      pairHref: null,
    };
  } else if (kind === "remote_disabled") {
    view = {
      title: "Remote access is off",
      desc: "Remote board access is disabled on the host.",
      login: null,
      hint: "Enable remote access on the host and restart Inspan:",
      cmd: "inspan board expose --tailscale",
      pairHref: null,
    };
  } else {
    view = {
      title: "Access denied",
      desc: error || "This browser is not allowed to access the remote board.",
      login: null,
      hint: "Check your remote access configuration on the host:",
      cmd: "inspan doctor",
      pairHref: null,
    };
  }
  return { ...view, detail: error && error !== view.desc ? error : "" };
}
