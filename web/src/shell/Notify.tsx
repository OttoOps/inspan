import { useCallback, useEffect, useReducer, useRef, useState } from "react";
import { filterOf } from "../filter/contexts";
import { useFilterController } from "../filter/FilterProvider";
import { cardDesc, extOf, filterCtx, matches } from "../filter/match";
import { useBoard, useBoardStore } from "../store/react";
import { freshCards, freshNote, notifyHint, notifyOptions, notifyTitle, notifyWord, shouldNotify, withSeen, type Permission } from "./notify";

const SAY_DELAY_MS = 60;

function supported(): boolean {
  return typeof window !== "undefined" && "Notification" in window;
}

function permission(): Permission | null {
  return supported() ? Notification.permission : null;
}

async function askPermission(): Promise<void> {
  try {
    await Notification.requestPermission();
  } catch {
    return;
  }
}

function useAnnounce(): [string, (text: string) => void] {
  const [said, setSaid] = useState("");
  const timer = useRef(0);
  useEffect(() => () => window.clearTimeout(timer.current), []);
  const say = useCallback((text: string) => {
    setSaid("");
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => setSaid(text), SAY_DELAY_MS);
  }, []);
  return [said, say];
}

export function useNotifyNew(onUnsupported: () => void): string {
  const cards = useBoard((s) => s.board?.cards);
  const auth = useBoard((s) => s.auth);
  const store = useBoardStore();
  const filters = useFilterController();
  const [said, say] = useAnnounce();
  const seen = useRef<Set<string> | null>(null);
  const unsupported = useRef(false);
  const latest = useRef(onUnsupported);
  latest.current = onUnsupported;

  useEffect(() => {
    if (auth || !cards) return;
    if (seen.current === null) {
      seen.current = withSeen(new Set(), cards);
      return;
    }
    const fresh = freshCards(cards, seen.current);
    seen.current = withSeen(seen.current, cards);
    if (!fresh.length) return;
    say(freshNote(fresh));
    if (!shouldNotify(document.hidden, permission(), unsupported.current)) return;
    const active = filters?.getSnapshot().active ?? null;
    const { board, flow } = store.getState();
    const only = active ? filterOf(active.spec) : null;
    const where = only && board ? filterCtx(board, extOf(board.flow ? flow.data : null)) : null;
    for (const c of fresh) {
      if (only && where && !matches(cardDesc(c, where), only, where.known)) continue;
      try {
        new Notification(notifyTitle(c), notifyOptions(c));
      } catch (err) {
        if (err instanceof Error && err.name === "TypeError") {
          unsupported.current = true;
          latest.current();
          break;
        }
      }
    }
  }, [cards, auth, filters, store, say]);

  return said;
}

export function NotifyButton() {
  const auth = useBoard((s) => s.auth);
  const [unsupported, setUnsupported] = useState(false);
  const [, repaint] = useReducer((n: number) => n + 1, 0);
  const said = useNotifyNew(useCallback(() => setUnsupported(true), []));
  const perm = permission();
  const word = perm ? notifyWord(perm, unsupported) : "";

  const click = async () => {
    if (!unsupported && Notification.permission === "default") await askPermission();
    repaint();
  };

  return (
    <>
      <span className="sr" role="status" aria-atomic="true">
        {said}
      </span>
      {perm && !auth ? (
        <button
          className="hbtn ib notify-btn"
          type="button"
          aria-label={word}
          aria-disabled={!unsupported && perm === "default" ? undefined : "true"}
          title={notifyHint(perm, unsupported)}
          onClick={() => void click()}
        >
          <svg className="ico" viewBox="0 0 16 16" aria-hidden="true" focusable="false">
            <path d="M4 11V7a4 4 0 0 1 8 0v4l1 1.5H3Z M6.5 14h3" />
          </svg>
        </button>
      ) : null}
    </>
  );
}
