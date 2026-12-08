import { useCallback } from "react";
import type { EdgeEdit, EdgeReply, IssueEdit, IssueEditReply, OptInReply } from "../api/board";
import { FLOW_FORGE } from "../forge";
import { usePaneMemory } from "../panes/memory";
import { edgeLabel } from "../panes/queue";
import { useBoard, useBoardStore } from "../store/react";

export interface EditFeedback {
  nodeId: string;
  ok: boolean;
  text: string;
  retry: EdgeEdit | null;
}

export interface PendingConfirm {
  nodeId: string;
  from: string;
  to: string;
}

export interface FieldAsk {
  nodeId: string;
  field: "blocker" | "parent" | "track" | "priority";
}

export const EDIT_KEY = "graph:edit";
export const CONFIRM_KEY = "graph:confirm";
export const OPTIN_KEY = "graph:optin";
export const FIELD_KEY = "graph:field";

const errText = (e: unknown) => (e instanceof Error ? e.message : String(e));
const VERB: Readonly<Record<string, string>> = { add: "Linked", confirm: "Confirmed", remove: "Removed", dismiss: "Dismissed", restore: "Restored" };

export interface Edits {
  busy: boolean;
  feedback: EditFeedback | null;
  confirm: PendingConfirm | null;
  optInFeedback: EditFeedback | null;
  setConfirm(c: PendingConfirm | null): void;
  clear(nodeId: string): void;
  edge(nodeId: string, edit: EdgeEdit): Promise<{ res: EdgeReply | null; said: string }>;
  issue(nodeId: string, edit: IssueEdit): Promise<{ res: IssueEditReply | null; said: string }>;
  optIn(nodeId: string, on: boolean): Promise<{ res: OptInReply | null; said: string }>;
}

export function useEdits(): Edits {
  const store = useBoardStore();
  const busy = useBoard((s) => s.flowBusy);
  const [feedback, setFeedback] = usePaneMemory<EditFeedback | null>(EDIT_KEY, null);
  const [confirm, setConfirmMem] = usePaneMemory<PendingConfirm | null>(CONFIRM_KEY, null);
  const [optInFeedback, setOptIn] = usePaneMemory<EditFeedback | null>(OPTIN_KEY, null);
  const label = useCallback((id: string) => edgeLabel(store.getState().flow.data, id), [store]);

  const say = useCallback(
    (nodeId: string, ok: boolean, text: string, retry: EdgeEdit | null = null) => {
      setConfirmMem(null);
      setFeedback({ nodeId, ok, text, retry });
      return text;
    },
    [setFeedback, setConfirmMem],
  );

  const edge = useCallback(
    async (nodeId: string, edit: EdgeEdit) => {
      if (store.getState().flowBusy) return { res: null, said: "" };
      say(nodeId, true, "Updating...");
      try {
        const res = await store.editEdge(edit);
        if (!res) return { res, said: say(nodeId, false, "Another graph change is still saving.") };
        if (res.ok) {
          const verb = VERB[res.action ?? edit.action] ?? "Updated";
          const text = res.refreshError ? `${verb}, but refreshing graph failed: ${res.refreshError}` : `${verb} ${res.kind ?? edit.kind} link.`;
          return { res, said: say(nodeId, !res.refreshError, text) };
        }
        const retry = res.conflict && edit.kind === "parent" ? { ...edit, replaceParent: true } : null;
        const prefix = res.permission ? "[permission] " : res.conflict && res.existingParent ? `Already has parent ${label(res.existingParent)}: ` : "";
        return { res, said: say(nodeId, false, `${prefix}${res.error || "Could not update edge"}`, retry) };
      } catch (e) {
        return { res: null, said: say(nodeId, false, errText(e)) };
      }
    },
    [store, say, label],
  );

  const issue = useCallback(
    async (nodeId: string, edit: IssueEdit) => {
      if (store.getState().flowBusy) return { res: null, said: "" };
      say(nodeId, true, "Updating issue...");
      try {
        const res = await store.editIssue(edit);
        if (!res) return { res, said: say(nodeId, false, "Another graph change is still saving.") };
        if (res.ok) {
          const parts: string[] = [];
          if ("track" in edit) parts.push(edit.track === null ? "cleared track" : `set track to ${res.track || edit.track}`);
          if ("priority" in edit) parts.push(edit.priority === null ? "cleared priority" : `set priority to ${res.priority || edit.priority}`);
          const sum = parts.length ? parts.join(" and ") : "updated issue";
          const text = res.refreshError ? `Updated issue, but refreshing graph failed: ${res.refreshError}` : `${sum.charAt(0).toUpperCase()}${sum.slice(1)}.`;
          return { res, said: say(nodeId, !res.refreshError, text) };
        }
        return { res, said: say(nodeId, false, res.errors?.[0]?.message || "Could not update issue") };
      } catch (e) {
        return { res: null, said: say(nodeId, false, errText(e)) };
      }
    },
    [store, say],
  );

  const optIn = useCallback(
    async (nodeId: string, on: boolean) => {
      if (store.getState().flowBusy) return { res: null, said: "" };
      setConfirmMem(null);
      setOptIn({ nodeId, ok: true, text: on ? "Adding to the flow..." : "Taking out of the flow...", retry: null });
      const put = (ok: boolean, text: string) => {
        setOptIn({ nodeId, ok, text, retry: null });
        return text;
      };
      try {
        const res = await store.optIn(nodeId, on);
        if (!res) return { res, said: put(false, "Another graph change is still saving.") };
        if (res.ok) {
          const lbl = `“${res.label ?? ""}”`;
          let text = res.status === "unchanged" ? `${lbl} is already ${on ? "on" : "off"} this issue.` : on ? `Added ${lbl} on ${FLOW_FORGE.name}.` : `Removed ${lbl} on ${FLOW_FORGE.name}.`;
          if (res.refreshError) text += ` Refreshing the graph failed: ${res.refreshError}`;
          return { res, said: put(!res.refreshError, text) };
        }
        return { res, said: put(false, `${res.permission ? "[permission] " : ""}${res.error || "Could not change the flow opt-in"}`) };
      } catch (e) {
        return { res: null, said: put(false, errText(e)) };
      }
    },
    [store, setOptIn, setConfirmMem],
  );

  const setConfirm = useCallback(
    (c: PendingConfirm | null) => {
      if (c) setFeedback(null);
      setConfirmMem(c);
    },
    [setFeedback, setConfirmMem],
  );

  const clear = useCallback(
    (nodeId: string) => {
      setFeedback((f) => (f && f.nodeId !== nodeId ? null : f));
      setConfirmMem((c) => (c && c.nodeId !== nodeId ? null : c));
      setOptIn((f) => (f && f.nodeId !== nodeId ? null : f));
    },
    [setFeedback, setConfirmMem, setOptIn],
  );

  return { busy, feedback, confirm, optInFeedback, setConfirm, clear, edge, issue, optIn };
}
