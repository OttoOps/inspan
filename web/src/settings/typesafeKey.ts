import type { TypesafeKeyStatus } from "../api/generated/TypesafeKeyStatus";
import type { TypesafeKeyTest } from "../api/generated/TypesafeKeyTest";
import { plain } from "../panes/markdown";

export interface KeyLine {
  text: string;
  tone: "" | "good" | "bad";
}

const EXTERNAL = "Change typesafe.apiKey in the config file to replace or remove it.";

export function keyLine(s: TypesafeKeyStatus): KeyLine {
  const from =
    s.source === "managed"
      ? "Inspan keeps it in its own key file."
      : s.source === "file"
        ? "It comes from a file inspan does not manage. " + EXTERNAL
        : s.source === "env"
          ? "It comes from an environment variable. " + EXTERNAL
          : "";
  if (s.state === "notSet" && s.source === "managed") {
    return { text: "Not set. A key file inspan wrote is still on disk; Remove key deletes it.", tone: "bad" };
  }
  if (s.state === "notSet") return { text: "Not set.", tone: "" };
  if (s.state === "set") return { text: ["Set.", from].filter(Boolean).join(" "), tone: "good" };
  return { text: ["Unreadable.", plain(s.problem ?? ""), from].filter(Boolean).join(" "), tone: "bad" };
}

export function testLine(t: TypesafeKeyTest): KeyLine {
  if (t.ok) return { text: `TypeSafe accepted the key and answered with ${t.model ?? "its model"} in ${t.latencyMs} ms.`, tone: "good" };
  const why = plain(t.message);
  return { text: t.code ? `${why} (${t.code})` : why, tone: "bad" };
}

export function testHint(s: TypesafeKeyStatus): string {
  if (!s.enabled) return "Turn TypeSafe on and save the settings to test the key.";
  if (s.state === "notSet") return "Set a key to test it.";
  return "";
}
